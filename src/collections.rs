//! osu!lazer beatmap collections: the `BeatmapCollection` table in
//! client.realm (ID, Name, BeatmapMD5Hashes, LastModified), plus a read-only
//! index of the installed beatmaps so collection entries can be shown by name,
//! and osu!stable's collection.db format for import / export.

use crate::realm::*;
use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Collection {
    pub id: String,
    pub name: String,
    pub hashes: Vec<String>,
    /// Unix milliseconds.
    pub modified: i64,
}

/// A wanted end state for one collection, written by `Collections::apply`.
pub enum Change {
    /// Create (when the ID is new) or overwrite name + beatmap list.
    Upsert { id: String, name: String, hashes: Vec<String> },
    Delete { id: String },
}

/// One installed difficulty, for display and search.
pub struct Beatmap {
    pub md5: String,
    pub artist: String,
    pub title: String,
    pub diff: String,
    pub mapper: String,
    pub stars: f64,
    /// Ruleset short name: osu, taiko, fruits, mania.
    pub mode: String,
    /// BeatmapOnlineStatus: -3 none, -2 graveyard, -1 wip, 0 pending, 1 ranked, 2 approved, 3 qualified, 4 loved.
    pub status: i64,
    pub map_id: i64,
    pub set_id: i64,
    /// Milliseconds.
    pub length: f64,
    pub tags: String,
}

// ---- small value helpers ----

fn get(obj: Ptr, prop: i64) -> Result<Value, String> {
    let mut v = Value { data: [0; 2], ty: TYPE_NULL };
    check(unsafe { realm_get_value(obj, prop, &mut v) })?;
    Ok(v)
}

fn as_string(v: &Value) -> String {
    if v.ty != TYPE_STRING {
        return String::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(v.data[0] as *const u8, v.data[1] as usize) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn get_string(obj: Ptr, prop: Option<i64>) -> String {
    prop.and_then(|p| get(obj, p).ok()).map(|v| as_string(&v)).unwrap_or_default()
}

fn get_int(obj: Ptr, prop: Option<i64>) -> i64 {
    match prop.and_then(|p| get(obj, p).ok()) {
        Some(v) if v.ty == TYPE_INT => v.data[0] as i64,
        _ => 0,
    }
}

fn get_double(obj: Ptr, prop: Option<i64>) -> f64 {
    match prop.and_then(|p| get(obj, p).ok()) {
        Some(v) if v.ty == TYPE_DOUBLE => f64::from_bits(v.data[0]),
        _ => 0.0,
    }
}

/// Linked (or embedded) object behind a link property, if set.
fn linked(obj: Ptr, prop: Option<i64>) -> Option<Handle> {
    let p = unsafe { realm_get_linked_object(obj, prop?) };
    (!p.is_null()).then(|| Handle(p))
}

fn all_objects(realm: Ptr, class: u32, query: &str) -> Result<Vec<Handle>, String> {
    let q = cstr(query);
    unsafe {
        let query = handle(realm_query_parse(realm, class, q.as_ptr(), 0, std::ptr::null()))?;
        let res = handle(realm_query_find_all(query.0))?;
        let mut n = 0;
        check(realm_results_count(res.0, &mut n))?;
        (0..n).map(|i| handle(realm_results_get_object(res.0, i))).collect()
    }
}

/// "0a1b…" (with or without dashes) → UUID value, bytes in storage order (the reverse of `uuid_string`).
fn now_timestamp() -> Value {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Value { data: [d.as_secs(), d.subsec_nanos() as u64], ty: TYPE_TIMESTAMP }
}

fn timestamp_ms(v: &Value) -> i64 {
    if v.ty != TYPE_TIMESTAMP {
        return 0;
    }
    v.data[0] as i64 * 1000 + (v.data[1] as u32 as i32 / 1_000_000) as i64
}

// ---- the collections table ----

pub struct Collections {
    realm: Realm,
    class: u32,
    id: i64,
    name: i64,
    hashes: i64,
    modified: i64,
}

impl Collections {
    pub fn open(path: &Path) -> Result<Collections, String> {
        let realm = Realm::open(path)?;
        let class = class_key(realm.0, "BeatmapCollection")?;
        let prop = |name: &str| prop_key(realm.0, class, "BeatmapCollection", name);
        Ok(Collections {
            class,
            id: prop("ID")?,
            name: prop("Name")?,
            hashes: prop("BeatmapMD5Hashes")?,
            modified: prop("LastModified")?,
            realm,
        })
    }

    pub fn list(&self) -> Result<Vec<Collection>, String> {
        let objs = all_objects(self.realm.0, self.class, "TRUEPREDICATE SORT(Name ASC)")?;
        objs.iter()
            .map(|o| {
                let id = get(o.0, self.id)?;
                if id.ty != TYPE_UUID {
                    return Err("BeatmapCollection.ID is not a UUID".into());
                }
                let list = handle(unsafe { realm_get_list(o.0, self.hashes) })?;
                let mut n = 0;
                check(unsafe { realm_list_size(list.0, &mut n) })?;
                let mut hashes = Vec::with_capacity(n);
                for i in 0..n {
                    let mut v = Value { data: [0; 2], ty: TYPE_NULL };
                    check(unsafe { realm_list_get(list.0, i, &mut v) })?;
                    hashes.push(as_string(&v));
                }
                Ok(Collection {
                    id: uuid_string(&unsafe { std::mem::transmute::<[u64; 2], [u8; 16]>(id.data) }),
                    name: as_string(&get(o.0, self.name)?),
                    hashes,
                    modified: timestamp_ms(&get(o.0, self.modified)?),
                })
            })
            .collect()
    }

    /// Writes all changes in one transaction. Returns how many collections changed.
    pub fn apply(&self, changes: &[Change]) -> Result<usize, String> {
        let r = self.realm.0;
        let find = |id: &str| -> Result<Option<Handle>, String> {
            let mut found = false;
            let p = unsafe { realm_object_find_with_primary_key(r, self.class, uuid_value(id)?, &mut found) };
            if p.is_null() {
                return if found { Err(last_error()) } else { Ok(None) };
            }
            Ok(Some(Handle(p)))
        };
        self.realm.write(|| {
            let mut done = 0;
            for c in changes {
                match c {
                    Change::Delete { id } => {
                        if let Some(o) = find(id)? {
                            check(unsafe { realm_object_delete(o.0) })?;
                            done += 1;
                        }
                    }
                    Change::Upsert { id, name, hashes } => {
                        let o = match find(id)? {
                            Some(o) => o,
                            None => handle(unsafe { realm_object_create_with_primary_key(r, self.class, uuid_value(id)?) })?,
                        };
                        check(unsafe { realm_set_value(o.0, self.name, string_value(name), false) })?;
                        check(unsafe { realm_set_value(o.0, self.modified, now_timestamp(), false) })?;
                        let list = handle(unsafe { realm_get_list(o.0, self.hashes) })?;
                        check(unsafe { realm_list_clear(list.0) })?;
                        let mut seen = HashSet::new();
                        for h in hashes.iter().filter(|h| seen.insert(h.to_ascii_lowercase())) {
                            let mut n = 0;
                            check(unsafe { realm_list_size(list.0, &mut n) })?;
                            check(unsafe { realm_list_insert(list.0, n, string_value(h)) })?;
                        }
                        done += 1;
                    }
                }
            }
            Ok(done)
        })
    }

    /// Every installed difficulty (beatmap sets not pending deletion).
    pub fn beatmaps(&self) -> Result<Vec<Beatmap>, String> {
        let r = self.realm.0;
        let set_class = class_key(r, "BeatmapSet")?;
        let map_class = class_key(r, "Beatmap")?; // BeatmapInfo is [MapTo("Beatmap")]
        let opt = |class: u32, cname: &str, name: &str| prop_key(r, class, cname, name).ok();
        let set_beatmaps = prop_key(r, set_class, "BeatmapSet", "Beatmaps")?;
        let set_online = opt(set_class, "BeatmapSet", "OnlineID");
        let md5 = prop_key(r, map_class, "Beatmap", "MD5Hash")?;
        let (diff, stars, online, status, length) = (
            opt(map_class, "Beatmap", "DifficultyName"),
            opt(map_class, "Beatmap", "StarRating"),
            opt(map_class, "Beatmap", "OnlineID"),
            opt(map_class, "Beatmap", "Status"), // StatusInt is [MapTo("Status")]
            opt(map_class, "Beatmap", "Length"),
        );
        let (ruleset, metadata) = (opt(map_class, "Beatmap", "Ruleset"), opt(map_class, "Beatmap", "Metadata"));
        let ruleset_short = class_key(r, "Ruleset").ok().and_then(|c| opt(c, "Ruleset", "ShortName"));
        let meta = class_key(r, "BeatmapMetadata").ok();
        let mopt = |name: &str| meta.and_then(|c| opt(c, "BeatmapMetadata", name));
        let (title, artist, tags, author) = (mopt("Title"), mopt("Artist"), mopt("Tags"), mopt("Author"));
        let username = class_key(r, "RealmUser").ok().and_then(|c| opt(c, "RealmUser", "Username"));

        let mut out = Vec::new();
        let filter = if opt(set_class, "BeatmapSet", "DeletePending").is_some() { "DeletePending == false" } else { "TRUEPREDICATE" };
        for set in all_objects(r, set_class, filter)? {
            let set_id = get_int(set.0, set_online);
            let list = handle(unsafe { realm_get_list(set.0, set_beatmaps) })?;
            let mut n = 0;
            check(unsafe { realm_list_size(list.0, &mut n) })?;
            for i in 0..n {
                let m = handle(unsafe { realm_list_get_linked_object(list.0, i) })?;
                let md = linked(m.0, metadata);
                let mp = md.as_ref().map_or(std::ptr::null_mut(), |h| h.0);
                let mapper = md.as_ref().and_then(|h| linked(h.0, author)).map(|a| get_string(a.0, username)).unwrap_or_default();
                let field = |p| if mp.is_null() { String::new() } else { get_string(mp, p) };
                out.push(Beatmap {
                    md5: get_string(m.0, Some(md5)),
                    artist: field(artist),
                    title: field(title),
                    diff: get_string(m.0, diff),
                    mapper,
                    stars: get_double(m.0, stars),
                    mode: linked(m.0, ruleset).map(|rs| get_string(rs.0, ruleset_short)).unwrap_or_default(),
                    status: get_int(m.0, status),
                    map_id: get_int(m.0, online),
                    set_id,
                    length: get_double(m.0, length),
                    tags: field(tags),
                });
            }
        }
        out.retain(|b| !b.md5.is_empty());
        Ok(out)
    }
}

/// Lowercased words of the query must all appear in artist/title/diff/mapper/tags.
/// Also understands stars>5, stars<=6.5, mode=taiko (osu/taiko/fruits/catch/mania),
/// status=ranked (ranked/approved/qualified/loved/pending/wip/graveyard).
pub fn matches(b: &Beatmap, query: &str) -> bool {
    let hay = format!("{} {} {} {} {} {}", b.artist, b.title, b.diff, b.mapper, b.tags, b.md5).to_lowercase();
    query.split_whitespace().all(|word| {
        let w = word.to_lowercase();
        for op in [">=", "<=", ">", "<", "="] {
            if let Some((key, val)) = w.split_once(op) {
                match key {
                    "stars" | "star" | "sr" => {
                        let Ok(v) = val.parse::<f64>() else { return false };
                        return match op {
                            ">=" => b.stars >= v,
                            "<=" => b.stars <= v,
                            ">" => b.stars > v,
                            "<" => b.stars < v,
                            _ => (b.stars - v).abs() < 0.05,
                        };
                    }
                    "mode" | "m" if op == "=" => {
                        let val = if val == "catch" || val == "ctb" { "fruits" } else if val == "std" { "osu" } else { val };
                        return b.mode == val;
                    }
                    "status" | "s" if op == "=" => return status_name(b.status) == val,
                    _ => {}
                }
            }
        }
        hay.contains(&w)
    })
}

pub fn status_name(s: i64) -> &'static str {
    match s {
        -4 => "modified",
        -2 => "graveyard",
        -1 => "wip",
        0 => "pending",
        1 => "ranked",
        2 => "approved",
        3 => "qualified",
        4 => "loved",
        _ => "unknown",
    }
}

// ---- osu!stable collection.db ----
// int32 version, int32 count, then per collection: string name, int32 n, n × string MD5.
// Strings: 0x00 (null) or 0x0b + ULEB128 byte length + UTF-8.

const STABLE_VERSION: i32 = 20150203;

pub fn read_collection_db(bytes: &[u8]) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut pos = 0usize;
    let bad = || "Not a valid osu! collection.db file".to_string();
    let int = |pos: &mut usize| -> Result<i32, String> {
        let b = bytes.get(*pos..*pos + 4).ok_or_else(bad)?;
        *pos += 4;
        Ok(i32::from_le_bytes(b.try_into().unwrap()))
    };
    let string = |pos: &mut usize| -> Result<String, String> {
        match bytes.get(*pos) {
            Some(0x00) => {
                *pos += 1;
                Ok(String::new())
            }
            Some(0x0b) => {
                *pos += 1;
                let (mut len, mut shift) = (0usize, 0);
                loop {
                    let b = *bytes.get(*pos).ok_or_else(bad)?;
                    *pos += 1;
                    len |= ((b & 0x7f) as usize) << shift;
                    if b & 0x80 == 0 {
                        break;
                    }
                    shift += 7;
                    if shift > 28 {
                        return Err(bad());
                    }
                }
                let s = bytes.get(*pos..*pos + len).ok_or_else(bad)?;
                *pos += len;
                Ok(String::from_utf8_lossy(s).into_owned())
            }
            _ => Err(bad()),
        }
    };
    let _version = int(&mut pos)?;
    let count = int(&mut pos)?;
    if count < 0 {
        return Err(bad());
    }
    let mut out = Vec::new();
    for _ in 0..count {
        let name = string(&mut pos)?;
        let n = int(&mut pos)?;
        if n < 0 || n as usize > bytes.len() {
            return Err(bad());
        }
        let hashes = (0..n).map(|_| string(&mut pos)).collect::<Result<Vec<_>, _>>()?;
        out.push((name, hashes.into_iter().filter(|h| !h.is_empty()).collect()));
    }
    Ok(out)
}

pub fn write_collection_db(cols: &[(String, Vec<String>)]) -> Vec<u8> {
    fn string(out: &mut Vec<u8>, s: &str) {
        out.push(0x0b);
        let mut n = s.len();
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            out.push(if n > 0 { b | 0x80 } else { b });
            if n == 0 {
                break;
            }
        }
        out.extend_from_slice(s.as_bytes());
    }
    let mut out = Vec::new();
    out.extend_from_slice(&STABLE_VERSION.to_le_bytes());
    out.extend_from_slice(&(cols.len() as i32).to_le_bytes());
    for (name, hashes) in cols {
        string(&mut out, name);
        out.extend_from_slice(&(hashes.len() as i32).to_le_bytes());
        for h in hashes {
            string(&mut out, h);
        }
    }
    out
}

// ---- tests ----

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn collection_db_roundtrip() {
        let long = "x".repeat(300); // needs a 2-byte ULEB128 length
        let cols = vec![("Farm ★".to_string(), vec!["a".repeat(32), "b".repeat(32)]), (long.clone(), vec![])];
        let bytes = write_collection_db(&cols);
        assert_eq!(&bytes[..4], &20150203i32.to_le_bytes());
        assert_eq!(read_collection_db(&bytes).unwrap(), cols);
        assert!(read_collection_db(&bytes[..bytes.len() - 3]).is_err());
        assert!(read_collection_db(b"junk").is_err());
    }

    #[test]
    fn uuid_roundtrip() {
        let id = "00010203-0405-0607-0809-0a0b0c0d0e0f";
        let v = uuid_value(id).unwrap();
        assert_eq!(uuid_string(&unsafe { std::mem::transmute::<[u64; 2], [u8; 16]>(v.data) }), id);
        assert!(uuid_value("nope").is_err());
    }

    fn bm(stars: f64, mode: &str, status: i64) -> Beatmap {
        Beatmap {
            md5: "m".into(), artist: "Camellia".into(), title: "Ghost".into(), diff: "Extra".into(), mapper: "Someone".into(),
            stars, mode: mode.into(), status, map_id: 1, set_id: 1, length: 0.0, tags: "".into(),
        }
    }

    #[test]
    fn search() {
        let b = bm(6.2, "osu", 1);
        assert!(matches(&b, "camellia ghost"));
        assert!(matches(&b, "stars>6 mode=osu status=ranked"));
        assert!(!matches(&b, "stars<6"));
        assert!(!matches(&b, "mode=taiko"));
        assert!(matches(&bm(3.0, "fruits", 4), "mode=ctb status=loved"));
    }

    // ---- a tiny lazer-shaped realm, built from scratch for tests ----

    struct P(&'static str, i32, i32, &'static str, i32); // name, type, collection type, link target, flags
    const STR: i32 = 2;
    const INT: i32 = 0;
    const BOOL: i32 = 1;
    const DBL: i32 = 10;
    const TS: i32 = 8;
    const OBJ: i32 = 12;
    const UUID: i32 = 17;
    const LIST: i32 = 1;
    const PK: i32 = 2;
    const NULLABLE: i32 = 1;

    pub(crate) const TEST_SKIN: &str = "20000000-0000-4000-8000-000000000001";

    /// Creates `path` with the parts of lazer's schema this app uses.
    pub(crate) fn make_test_realm(path: &Path) {
        let classes: Vec<(&str, &str, i32, Vec<P>)> = vec![
            ("BeatmapCollection", "ID", 0, vec![P("ID", UUID, 0, "", PK), P("Name", STR, 0, "", 0), P("BeatmapMD5Hashes", STR, LIST, "", 0), P("LastModified", TS, 0, "", 0)]),
            ("BeatmapSet", "ID", 0, vec![P("ID", UUID, 0, "", PK), P("OnlineID", INT, 0, "", 0), P("DeletePending", BOOL, 0, "", 0), P("Beatmaps", OBJ, LIST, "Beatmap", 0)]),
            ("Beatmap", "ID", 0, vec![
                P("ID", UUID, 0, "", PK), P("DifficultyName", STR, 0, "", 0), P("MD5Hash", STR, 0, "", 0), P("StarRating", DBL, 0, "", 0),
                P("OnlineID", INT, 0, "", 0), P("Status", INT, 0, "", 0), P("Length", DBL, 0, "", 0),
                P("Ruleset", OBJ, 0, "Ruleset", NULLABLE), P("Metadata", OBJ, 0, "BeatmapMetadata", NULLABLE),
            ]),
            ("Ruleset", "ShortName", 0, vec![P("ShortName", STR, 0, "", PK)]),
            ("BeatmapMetadata", "", 0, vec![P("Title", STR, 0, "", 0), P("Artist", STR, 0, "", 0), P("Tags", STR, 0, "", 0), P("Author", OBJ, 0, "RealmUser", NULLABLE)]),
            ("RealmUser", "", 1, vec![P("Username", STR, 0, "", 0)]),
            ("Skin", "ID", 0, vec![
                P("ID", UUID, 0, "", PK), P("Name", STR, 0, "", 0), P("Creator", STR, 0, "", 0), P("InstantiationInfo", STR, 0, "", 0),
                P("Hash", STR, 0, "", 0), P("Protected", BOOL, 0, "", 0), P("DeletePending", BOOL, 0, "", 0), P("Files", OBJ, LIST, "RealmNamedFileUsage", 0),
            ]),
            ("RealmNamedFileUsage", "", 1, vec![P("Filename", STR, 0, "", 0), P("File", OBJ, 0, "File", NULLABLE)]),
            ("File", "Hash", 0, vec![P("Hash", STR, 0, "", PK)]),
        ];
        let mut keep: Vec<CString> = Vec::new();
        let mut c = |s: &str| {
            keep.push(CString::new(s).unwrap());
            keep.last().unwrap().as_ptr()
        };
        let infos: Vec<ClassInfo> = classes
            .iter()
            .map(|(name, pk, flags, props)| ClassInfo {
                name: c(name), primary_key: c(pk), num_properties: props.len(), num_computed_properties: 0, key: 0, flags: *flags,
            })
            .collect();
        let props: Vec<Vec<PropertyInfo>> = classes
            .iter()
            .map(|(_, _, _, props)| {
                props
                    .iter()
                    .map(|P(name, ty, coll, target, flags)| PropertyInfo {
                        name: c(name), public_name: c(""), ty: *ty, collection_type: *coll, link_target: c(target),
                        link_origin_property_name: c(""), key: 0, flags: *flags,
                    })
                    .collect()
            })
            .collect();
        let prop_ptrs: Vec<*const PropertyInfo> = props.iter().map(|p| p.as_ptr()).collect();
        let schema = Handle(unsafe { realm_schema_new(infos.as_ptr(), infos.len(), prop_ptrs.as_ptr()) });
        assert!(!schema.0.is_null(), "{}", last_error());
        let realm = Realm::open_with(path, |cfg| unsafe {
            realm_config_set_schema(cfg, schema.0);
            realm_config_set_schema_version(cfg, 1);
            realm_config_set_schema_mode(cfg, 0); // automatic
        })
        .unwrap();

        // Two beatmaps in one set ("Camellia - Ghost" [Extra] 6.2★ by Someone, [Hard] 4.1★), one deleted set.
        let r = realm.0;
        let ck = |n| class_key(r, n).unwrap();
        let pk = |cl, cn, n| prop_key(r, cl, cn, n).unwrap();
        let (set_c, map_c, rs_c, meta_c) = (ck("BeatmapSet"), ck("Beatmap"), ck("Ruleset"), ck("BeatmapMetadata"));
        let set_val = |o: Ptr, p: i64, v: Value| check(unsafe { realm_set_value(o, p, v, false) }).unwrap();
        let int = |i: i64| Value { data: [i as u64, 0], ty: TYPE_INT };
        let link_to = |o: &Handle| {
            let l = unsafe { realm_object_as_link(o.0) };
            Value { data: [l.table as u64, l.target as u64], ty: TYPE_LINK }
        };
        let mut n = 0u8;
        let mut uuid = || {
            n += 1;
            uuid_value(&format!("{n:032x}")).unwrap()
        };
        realm
            .write(|| {
                let osu = handle(unsafe { realm_object_create_with_primary_key(r, rs_c, string_value("osu")) })?;
                let meta = handle(unsafe { realm_object_create(r, meta_c) })?;
                set_val(meta.0, pk(meta_c, "BeatmapMetadata", "Title"), string_value("Ghost"));
                set_val(meta.0, pk(meta_c, "BeatmapMetadata", "Artist"), string_value("Camellia"));
                let author = handle(unsafe { realm_set_embedded(meta.0, pk(meta_c, "BeatmapMetadata", "Author")) })?;
                set_val(author.0, pk(ck("RealmUser"), "RealmUser", "Username"), string_value("Someone"));
                let skin_c = ck("Skin");
                for (id, name, creator) in [(TEST_SKIN, "-DT Reenix", "Reenix"), ("20000000-0000-4000-8000-000000000002", "Whitecat", "cyperdark")] {
                    let s = handle(unsafe { realm_object_create_with_primary_key(r, skin_c, uuid_value(id)?) })?;
                    set_val(s.0, pk(skin_c, "Skin", "Name"), string_value(name));
                    set_val(s.0, pk(skin_c, "Skin", "Creator"), string_value(creator));
                    set_val(s.0, pk(skin_c, "Skin", "InstantiationInfo"), string_value("osu.Game.Skinning.LegacySkin, osu.Game"));
                    set_val(s.0, pk(skin_c, "Skin", "Hash"), string_value(&"ab".repeat(32)));
                }
                for (deleted, maps) in [(false, vec![("Extra", "aa", 6.2), ("Hard", "bb", 4.1)]), (true, vec![("Gone", "cc", 1.0)])] {
                    let set = handle(unsafe { realm_object_create_with_primary_key(r, set_c, uuid()) })?;
                    set_val(set.0, pk(set_c, "BeatmapSet", "OnlineID"), int(42));
                    set_val(set.0, pk(set_c, "BeatmapSet", "DeletePending"), Value { data: [deleted as u64, 0], ty: TYPE_BOOL });
                    let list = handle(unsafe { realm_get_list(set.0, pk(set_c, "BeatmapSet", "Beatmaps")) })?;
                    for (i, (diff, md5, stars)) in maps.into_iter().enumerate() {
                        let m = handle(unsafe { realm_object_create_with_primary_key(r, map_c, uuid()) })?;
                        set_val(m.0, pk(map_c, "Beatmap", "DifficultyName"), string_value(diff));
                        set_val(m.0, pk(map_c, "Beatmap", "MD5Hash"), string_value(&md5.repeat(16)));
                        set_val(m.0, pk(map_c, "Beatmap", "StarRating"), Value { data: [f64::to_bits(stars), 0], ty: TYPE_DOUBLE });
                        set_val(m.0, pk(map_c, "Beatmap", "Status"), int(1));
                        set_val(m.0, pk(map_c, "Beatmap", "Ruleset"), link_to(&osu));
                        set_val(m.0, pk(map_c, "Beatmap", "Metadata"), link_to(&meta));
                        check(unsafe { realm_list_insert(list.0, i, link_to(&m)) })?;
                    }
                }
                Ok(())
            })
            .unwrap();
    }

    /// Writes a demo realm (fake library + 3 collections) for trying the GUI:
    /// OSR_FIXTURE=/path/client.realm cargo test --release -- --ignored write_fixture
    #[test]
    #[ignore]
    fn write_fixture() {
        let path = std::path::PathBuf::from(std::env::var("OSR_FIXTURE").expect("set OSR_FIXTURE"));
        make_test_realm(&path);
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR4nGNQOvMOK2IYWhIATHp3AfrznCYAAAAASUVORK5CYII=").unwrap();
        let hash = crate::store_blob(&path, &png).unwrap();
        let files = ["cursor.png", "cursortrail.png", "taiko/hit0.png"].map(|n| (n.to_string(), Some(hash.clone())));
        Db::open(&path).unwrap().set_files(TEST_SKIN, &files).unwrap();
        let h = |s: &str| s.repeat(16);
        Collections::open(&path)
            .unwrap()
            .apply(&[
                Change::Upsert { id: "10000000-0000-4000-8000-000000000001".into(), name: "Farm".into(), hashes: vec![h("aa"), h("bb"), h("ee"), "0bca43ebbcc2a0cee849c21553029da8".into()] },
                Change::Upsert { id: "10000000-0000-4000-8000-000000000002".into(), name: "Tournament pool".into(), hashes: vec![h("bb")] },
                Change::Upsert { id: "10000000-0000-4000-8000-000000000003".into(), name: "Empty".into(), hashes: vec![] },
            ])
            .unwrap();
    }

    #[test]
    fn collections_roundtrip() {
        let dir = std::env::temp_dir().join(format!("osr-coll-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.realm");
        make_test_realm(&path);

        let maps = Collections::open(&path).unwrap().beatmaps().unwrap();
        assert_eq!(maps.len(), 2, "deleted set is skipped");
        let extra = maps.iter().find(|b| b.diff == "Extra").unwrap();
        assert_eq!((extra.artist.as_str(), extra.title.as_str(), extra.mapper.as_str()), ("Camellia", "Ghost", "Someone"));
        assert_eq!((extra.mode.as_str(), extra.status, extra.set_id, extra.stars), ("osu", 1, 42, 6.2));
        assert_eq!(extra.md5, "aa".repeat(16));

        let (a, b) = ("11111111-2222-3333-4444-555555555555", "66666666-7777-8888-9999-aaaaaaaaaaaa");
        let h = |s: &str| s.repeat(16);
        let db = Collections::open(&path).unwrap();
        assert!(db.list().unwrap().is_empty());
        let n = db
            .apply(&[
                Change::Upsert { id: a.into(), name: "Zeta".into(), hashes: vec![h("aa"), h("dd"), h("aa")] },
                Change::Upsert { id: b.into(), name: "Alpha".into(), hashes: vec![] },
            ])
            .unwrap();
        assert_eq!(n, 2);
        drop(db);

        let db = Collections::open(&path).unwrap();
        let list = db.list().unwrap();
        assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Zeta"]);
        assert_eq!(list[1].id, a);
        assert_eq!(list[1].hashes, [h("aa"), h("dd")], "duplicates dropped, order kept");
        assert!(list[1].modified > 1_700_000_000_000);

        db.apply(&[Change::Upsert { id: a.into(), name: "Zeta 2".into(), hashes: vec![h("bb")] }, Change::Delete { id: b.into() }])
            .unwrap();
        let list = db.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].name.as_str(), list[0].hashes.clone()), ("Zeta 2", vec![h("bb")]));
        // Bad input rolls the whole transaction back.
        assert!(db.apply(&[Change::Delete { id: a.into() }, Change::Upsert { id: "bad".into(), name: "x".into(), hashes: vec![] }]).is_err());
        assert_eq!(db.list().unwrap().len(), 1);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
