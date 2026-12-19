//! Minimal hand-written bindings to realm-core's C API (src/realm.h) — only
//! what's needed to read and edit lazer's `Skin` objects (here) and its
//! beatmap collections (collections.rs).

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;

pub(crate) type Ptr = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Value {
    pub(crate) data: [u64; 2], // union realm_value.values (16 bytes)
    pub(crate) ty: i32,        // realm_value_type_e
}
pub(crate) const TYPE_NULL: i32 = 0;
pub(crate) const TYPE_INT: i32 = 1;
pub(crate) const TYPE_BOOL: i32 = 2;
pub(crate) const TYPE_STRING: i32 = 3;
pub(crate) const TYPE_TIMESTAMP: i32 = 5;
pub(crate) const TYPE_DOUBLE: i32 = 7;
pub(crate) const TYPE_LINK: i32 = 10;
pub(crate) const TYPE_UUID: i32 = 11;

#[repr(C)]
pub(crate) struct ClassInfo {
    pub(crate) name: *const c_char,
    pub(crate) primary_key: *const c_char,
    pub(crate) num_properties: usize,
    pub(crate) num_computed_properties: usize,
    pub(crate) key: u32,
    pub(crate) flags: i32,
}

#[repr(C)]
pub(crate) struct PropertyInfo {
    pub(crate) name: *const c_char,
    pub(crate) public_name: *const c_char,
    pub(crate) ty: i32,
    pub(crate) collection_type: i32,
    pub(crate) link_target: *const c_char,
    pub(crate) link_origin_property_name: *const c_char,
    pub(crate) key: i64,
    pub(crate) flags: i32,
}

#[repr(C)]
pub(crate) struct Link {
    pub(crate) table: u32,
    pub(crate) target: i64,
}

#[repr(C)]
struct Error {
    error: i32,
    categories: i32,
    message: *const c_char,
    user_code_error: Ptr,
    path: *const c_char,
}

// Only the tests build realms from scratch.
#[cfg(test)]
extern "C" {
    pub(crate) fn realm_schema_new(classes: *const ClassInfo, n: usize, props: *const *const PropertyInfo) -> Ptr;
    pub(crate) fn realm_config_set_schema(c: Ptr, s: Ptr);
    pub(crate) fn realm_config_set_schema_mode(c: Ptr, mode: i32);
    pub(crate) fn realm_config_set_schema_version(c: Ptr, v: u64);
    pub(crate) fn realm_object_create(r: Ptr, class: u32) -> Ptr;
    pub(crate) fn realm_set_embedded(obj: Ptr, prop: i64) -> Ptr;
}

extern "C" {
    pub(crate) fn realm_object_create_with_primary_key(r: Ptr, class: u32, pk: Value) -> Ptr;
    pub(crate) fn realm_object_find_with_primary_key(r: Ptr, class: u32, pk: Value, found: *mut bool) -> Ptr;
    pub(crate) fn realm_object_delete(obj: Ptr) -> bool;
    pub(crate) fn realm_list_get(list: Ptr, i: usize, out: *mut Value) -> bool;
    pub(crate) fn realm_list_insert(list: Ptr, i: usize, v: Value) -> bool;
    pub(crate) fn realm_list_clear(list: Ptr) -> bool;
    fn realm_get_last_error(err: *mut Error) -> bool;
    fn realm_clear_last_error() -> bool;
    pub(crate) fn realm_release(p: Ptr);
    pub(crate) fn realm_config_new() -> Ptr;
    pub(crate) fn realm_config_set_path(c: Ptr, path: *const c_char);
    pub(crate) fn realm_config_set_disable_format_upgrade(c: Ptr, v: bool);
    pub(crate) fn realm_config_set_scheduler(c: Ptr, s: Ptr);
    pub(crate) fn realm_scheduler_new(
        ud: Ptr,
        free: Option<extern "C" fn(Ptr)>,
        notify: extern "C" fn(Ptr, Ptr),
        is_on_thread: extern "C" fn(Ptr) -> bool,
        is_same_as: extern "C" fn(Ptr, Ptr) -> bool,
        can_deliver: extern "C" fn(Ptr) -> bool,
    ) -> Ptr;
    pub(crate) fn realm_open(c: Ptr) -> Ptr;
    pub(crate) fn realm_close(r: Ptr) -> bool;
    pub(crate) fn realm_begin_write(r: Ptr) -> bool;
    pub(crate) fn realm_commit(r: Ptr) -> bool;
    pub(crate) fn realm_rollback(r: Ptr) -> bool;
    fn realm_find_class(r: Ptr, name: *const c_char, found: *mut bool, out: *mut ClassInfo) -> bool;
    fn realm_find_property(r: Ptr, class: u32, name: *const c_char, found: *mut bool, out: *mut PropertyInfo) -> bool;
    pub(crate) fn realm_query_parse(r: Ptr, class: u32, q: *const c_char, nargs: usize, args: *const c_void) -> Ptr;
    pub(crate) fn realm_query_find_all(q: Ptr) -> Ptr;
    pub(crate) fn realm_results_count(res: Ptr, out: *mut usize) -> bool;
    pub(crate) fn realm_results_get_object(res: Ptr, i: usize) -> Ptr;
    pub(crate) fn realm_get_value(obj: Ptr, prop: i64, out: *mut Value) -> bool;
    pub(crate) fn realm_set_value(obj: Ptr, prop: i64, v: Value, is_default: bool) -> bool;
    pub(crate) fn realm_get_linked_object(obj: Ptr, prop: i64) -> Ptr;
    pub(crate) fn realm_object_as_link(obj: Ptr) -> Link;
    fn realm_object_get_or_create_with_primary_key(r: Ptr, class: u32, pk: Value, did_create: *mut bool) -> Ptr;
    pub(crate) fn realm_get_list(obj: Ptr, prop: i64) -> Ptr;
    pub(crate) fn realm_list_size(list: Ptr, out: *mut usize) -> bool;
    pub(crate) fn realm_list_get_linked_object(list: Ptr, i: usize) -> Ptr;
    pub(crate) fn realm_list_insert_embedded(list: Ptr, i: usize) -> Ptr;
    fn realm_list_erase(list: Ptr, i: usize) -> bool;
}

/// Owned realm handle, released on drop.
pub(crate) struct Handle(pub(crate) Ptr);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { realm_release(self.0) }
    }
}

pub(crate) fn last_error() -> String {
    unsafe {
        let mut e: Error = std::mem::zeroed();
        if !realm_get_last_error(&mut e) || e.message.is_null() {
            return "unknown realm error".into();
        }
        let msg = CStr::from_ptr(e.message).to_string_lossy().into_owned();
        realm_clear_last_error();
        msg
    }
}

pub(crate) fn check(ok: bool) -> Result<(), String> {
    if ok { Ok(()) } else { Err(last_error()) }
}

pub(crate) fn handle(p: Ptr) -> Result<Handle, String> {
    if p.is_null() { Err(last_error()) } else { Ok(Handle(p)) }
}

pub(crate) fn cstr(s: &str) -> CString {
    CString::new(s).expect("no NUL in literal")
}

pub(crate) fn string_value(s: &str) -> Value {
    Value { data: [s.as_ptr() as u64, s.len() as u64], ty: TYPE_STRING }
}

pub(crate) fn class_key(realm: Ptr, name: &str) -> Result<u32, String> {
    let mut found = false;
    let mut ci: ClassInfo = unsafe { std::mem::zeroed() };
    check(unsafe { realm_find_class(realm, cstr(name).as_ptr(), &mut found, &mut ci) })?;
    if found { Ok(ci.key) } else { Err(format!("No {name} table in this database — is it an osu!lazer client.realm?")) }
}

pub(crate) fn prop_key(realm: Ptr, class: u32, class_name: &str, name: &str) -> Result<i64, String> {
    let mut found = false;
    let mut pi: PropertyInfo = unsafe { std::mem::zeroed() };
    check(unsafe { realm_find_property(realm, class, cstr(name).as_ptr(), &mut found, &mut pi) })?;
    if found { Ok(pi.key) } else { Err(format!("{class_name} has no {name} property")) }
}

/// Keys for a skin's files: Skin.Files -> RealmNamedFileUsage {Filename, File -> File {Hash}}.
struct FileKeys {
    files: i64,
    filename: i64,
    file: i64,
    file_class: u32,
    hash: i64,
}

pub struct Skin {
    pub id: String,
    pub name: String,
    pub creator: String,
    /// Skin class from InstantiationInfo, e.g. "LegacySkin".
    pub ty: String,
}

pub enum Edit {
    /// Sets each field that is Some.
    Update { name: Option<String>, creator: Option<String> },
    Delete,
}

/// An open realm; closed and released on drop.
pub(crate) struct Realm(pub(crate) Ptr);

impl Realm {
    pub(crate) fn open(path: &Path) -> Result<Realm, String> {
        Realm::open_with(path, |_| {})
    }

    /// `setup` can adjust the config before opening (tests set a schema with it).
    pub(crate) fn open_with(path: &Path, setup: impl FnOnce(Ptr)) -> Result<Realm, String> {
        let p = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        unsafe {
            let cfg = Handle(realm_config_new());
            realm_config_set_path(cfg.0, p.as_ptr());
            // Never upgrade the file to a format lazer can't read.
            realm_config_set_disable_format_upgrade(cfg.0, true);
            // Core has no built-in scheduler on Windows. We use the realm
            // synchronously on one thread and never want notifications.
            extern "C" fn notify(_: Ptr, _: Ptr) {}
            extern "C" fn yes(_: Ptr) -> bool { true }
            extern "C" fn same(_: Ptr, _: Ptr) -> bool { true }
            extern "C" fn no(_: Ptr) -> bool { false }
            let sched = Handle(realm_scheduler_new(std::ptr::null_mut(), None, notify, yes, same, no));
            realm_config_set_scheduler(cfg.0, sched.0);
            setup(cfg.0);
            // No schema set -> opens with whatever schema the file has.
            let realm = handle(realm_open(cfg.0)).map_err(|e| {
                if e.to_lowercase().contains("format") || e.to_lowercase().contains("version") {
                    format!("Cannot open this client.realm: its file format is newer than this tool's Realm.\n({e})")
                } else {
                    format!("Failed to open realm: {e}")
                }
            })?;
            let p = realm.0;
            std::mem::forget(realm); // ownership moves to Realm
            Ok(Realm(p))
        }
    }

    /// Runs `f` in a write transaction: committed if it returns Ok, else rolled back.
    pub(crate) fn write<T>(&self, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        check(unsafe { realm_begin_write(self.0) })?;
        let result = f().and_then(|v| check(unsafe { realm_commit(self.0) }).map(|_| v));
        if result.is_err() {
            unsafe { realm_rollback(self.0) };
        }
        result
    }
}

impl Drop for Realm {
    fn drop(&mut self) {
        unsafe {
            realm_close(self.0);
            realm_release(self.0);
        }
    }
}

pub struct Db {
    realm: Realm,
    class: u32,
    id: i64,
    name: i64,
    creator: i64,
    instantiation: i64,
    delete_pending: i64,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db, String> {
        let realm = Realm::open(path)?;
        let class = class_key(realm.0, "Skin")?;
        let prop = |name: &str| prop_key(realm.0, class, "Skin", name);
        Ok(Db {
            class,
            id: prop("ID")?,
            name: prop("Name")?,
            creator: prop("Creator")?,
            instantiation: prop("InstantiationInfo")?,
            delete_pending: prop("DeletePending")?,
            realm,
        })
    }

    /// User skins (Protected = built-ins like Argon/Triangles, never touched), sorted by name.
    fn objects(&self) -> Result<Vec<Handle>, String> {
        let q = cstr("Protected == false AND DeletePending == false SORT(Name ASC)");
        unsafe {
            let query = handle(realm_query_parse(self.realm.0, self.class, q.as_ptr(), 0, std::ptr::null()))?;
            let res = handle(realm_query_find_all(query.0))?;
            let mut n = 0;
            check(realm_results_count(res.0, &mut n))?;
            (0..n).map(|i| handle(realm_results_get_object(res.0, i))).collect()
        }
    }

    fn get(&self, obj: &Handle, prop: i64) -> Result<Value, String> {
        let mut v = Value { data: [0; 2], ty: TYPE_NULL };
        check(unsafe { realm_get_value(obj.0, prop, &mut v) })?;
        Ok(v)
    }

    fn get_string(&self, obj: &Handle, prop: i64) -> Result<String, String> {
        let v = self.get(obj, prop)?;
        if v.ty != TYPE_STRING {
            return Ok(String::new()); // null
        }
        let bytes = unsafe { std::slice::from_raw_parts(v.data[0] as *const u8, v.data[1] as usize) };
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn get_id(&self, obj: &Handle) -> Result<String, String> {
        let v = self.get(obj, self.id)?;
        if v.ty != TYPE_UUID {
            return Err("Skin.ID is not a UUID".into());
        }
        Ok(uuid_string(&unsafe { std::mem::transmute::<[u64; 2], [u8; 16]>(v.data) }))
    }

    fn find(&self, id: &str) -> Result<Handle, String> {
        for o in self.objects()? {
            if self.get_id(&o)?.eq_ignore_ascii_case(id) {
                return Ok(o);
            }
        }
        Err(format!("No skin with ID {id}"))
    }

    fn file_keys(&self) -> Result<FileKeys, String> {
        let r = self.realm.0;
        let usage = class_key(r, "RealmNamedFileUsage")?;
        let file_class = class_key(r, "File")?; // RealmFile is [MapTo("File")]
        Ok(FileKeys {
            files: prop_key(r, self.class, "Skin", "Files")?,
            filename: prop_key(r, usage, "RealmNamedFileUsage", "Filename")?,
            file: prop_key(r, usage, "RealmNamedFileUsage", "File")?,
            file_class,
            hash: prop_key(r, file_class, "File", "Hash")?,
        })
    }

    /// (usage object, filename, hash) for every entry of a Skin.Files list.
    fn usages(&self, list: &Handle, k: &FileKeys) -> Result<Vec<(Handle, String, String)>, String> {
        let mut n = 0;
        check(unsafe { realm_list_size(list.0, &mut n) })?;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let u = handle(unsafe { realm_list_get_linked_object(list.0, i) })?;
            let name = self.get_string(&u, k.filename)?;
            let f = unsafe { realm_get_linked_object(u.0, k.file) };
            let hash = if f.is_null() { String::new() } else { self.get_string(&Handle(f), k.hash)? };
            out.push((u, name, hash));
        }
        Ok(out)
    }

    /// (filename, SHA-256 hash) of every file in a skin, sorted by filename.
    pub fn files(&self, id: &str) -> Result<Vec<(String, String)>, String> {
        let k = self.file_keys()?;
        let list = handle(unsafe { realm_get_list(self.find(id)?.0, k.files) })?;
        let mut v: Vec<_> = self.usages(&list, &k)?.into_iter().map(|(_, n, h)| (n, h)).collect();
        v.sort_by_key(|(n, _)| n.to_lowercase());
        Ok(v)
    }

    /// Points each filename at a stored blob (Some(hash): replace, or add if
    /// missing) or removes it (None), in one transaction. The blobs must
    /// already be in files/. Filenames match case-insensitively, like lazer's
    /// lookups. Returns how many entries changed.
    pub fn set_files(&self, id: &str, changes: &[(String, Option<String>)]) -> Result<usize, String> {
        let k = self.file_keys()?;
        let skin = self.find(id)?;
        check(unsafe { realm_begin_write(self.realm.0) })?;
        let result = (|| {
            let list = handle(unsafe { realm_get_list(skin.0, k.files) })?;
            let mut done = 0;
            for (name, hash) in changes {
                let at = self.usages(&list, &k)?.iter().position(|(_, n, _)| n.eq_ignore_ascii_case(name));
                match (hash, at) {
                    (None, None) => continue,
                    (None, Some(i)) => check(unsafe { realm_list_erase(list.0, i) })?,
                    (Some(hash), at) => {
                        let mut created = false;
                        let f = handle(unsafe {
                            realm_object_get_or_create_with_primary_key(self.realm.0, k.file_class, string_value(hash), &mut created)
                        })?;
                        let usage = match at {
                            Some(i) => handle(unsafe { realm_list_get_linked_object(list.0, i) })?,
                            None => {
                                let mut n = 0;
                                check(unsafe { realm_list_size(list.0, &mut n) })?;
                                let u = handle(unsafe { realm_list_insert_embedded(list.0, n) })?;
                                check(unsafe { realm_set_value(u.0, k.filename, string_value(name), false) })?;
                                u
                            }
                        };
                        let link = unsafe { realm_object_as_link(f.0) };
                        let v = Value { data: [link.table as u64, link.target as u64], ty: TYPE_LINK };
                        check(unsafe { realm_set_value(usage.0, k.file, v, false) })?;
                    }
                }
                done += 1;
            }
            check(unsafe { realm_commit(self.realm.0) })?;
            Ok(done)
        })();
        if result.is_err() {
            unsafe { realm_rollback(self.realm.0) };
        }
        result
    }

    pub fn skins(&self) -> Result<Vec<Skin>, String> {
        self.objects()?
            .iter()
            .map(|o| {
                Ok(Skin {
                    id: self.get_id(o)?,
                    name: self.get_string(o, self.name)?,
                    creator: self.get_string(o, self.creator)?,
                    ty: skin_type(&self.get_string(o, self.instantiation)?),
                })
            })
            .collect()
    }

    /// Adds a copy of skin `id` as a new skin `new_id`, in one transaction. The
    /// copy points at the same stored blobs; editing either skin repoints only
    /// that skin's entries, so they stay independent.
    ///
    /// `hash` must be unique and non-empty. lazer matches imports against it (a
    /// shared one makes re-importing the original find the copy) and names the
    /// temp folder of its external editor after it (a blank one means the temp
    /// folder itself, which lazer empties first).
    pub fn duplicate(&self, id: &str, new_id: &str, name: &str, creator: &str, hash: &str) -> Result<(), String> {
        let r = self.realm.0;
        let k = self.file_keys()?;
        let hash_prop = prop_key(r, self.class, "Skin", "Hash")?;
        let src = self.find(id)?;
        self.realm.write(|| {
            let new = handle(unsafe { realm_object_create_with_primary_key(r, self.class, uuid_value(new_id)?) })?;
            let set = |o: &Handle, prop, v| check(unsafe { realm_set_value(o.0, prop, v, false) });
            set(&new, self.name, string_value(name))?;
            set(&new, self.creator, string_value(creator))?;
            set(&new, hash_prop, string_value(hash))?;
            set(&new, self.instantiation, string_value(&self.get_string(&src, self.instantiation)?))?;
            let from = handle(unsafe { realm_get_list(src.0, k.files) })?;
            let to = handle(unsafe { realm_get_list(new.0, k.files) })?;
            for (i, (usage, filename, _)) in self.usages(&from, &k)?.iter().enumerate() {
                let u = handle(unsafe { realm_list_insert_embedded(to.0, i) })?;
                set(&u, k.filename, string_value(filename))?;
                set(&u, k.file, self.get(usage, k.file)?)?;
            }
            Ok(())
        })
    }

    /// Applies all edits (keyed by skin id) in one transaction.
    /// Returns (id, old name) for each skin that was changed.
    pub fn apply(&self, edits: &[(String, Edit)]) -> Result<Vec<(String, String)>, String> {
        let objs = self.objects()?;
        let mut done = Vec::new();
        check(unsafe { realm_begin_write(self.realm.0) })?;
        let result = (|| {
            for o in &objs {
                let id = self.get_id(o)?;
                let Some((_, edit)) = edits.iter().find(|(e, _)| e.eq_ignore_ascii_case(&id)) else { continue };
                let old = self.get_string(o, self.name)?;
                let set = |prop, s: &String| check(unsafe { realm_set_value(o.0, prop, string_value(s), false) });
                match edit {
                    Edit::Update { name, creator } => {
                        if let Some(n) = name {
                            set(self.name, n)?;
                        }
                        if let Some(c) = creator {
                            set(self.creator, c)?;
                        }
                    }
                    // Same soft delete lazer uses: it purges DeletePending skins on next start.
                    Edit::Delete => {
                        let v = Value { data: [1, 0], ty: TYPE_BOOL };
                        check(unsafe { realm_set_value(o.0, self.delete_pending, v, false) })?;
                    }
                }
                done.push((id, old));
            }
            check(unsafe { realm_commit(self.realm.0) })
        })();
        if let Err(e) = result {
            unsafe { realm_rollback(self.realm.0) };
            return Err(e);
        }
        Ok(done)
    }
}

/// Canonical 8-4-4-4-12 lowercase hex, bytes in storage order (same as Realm JS's UUID.toString()).
pub(crate) fn uuid_string(b: &[u8; 16]) -> String {
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

pub(crate) fn uuid_value(id: &str) -> Result<Value, String> {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("Not a valid ID: {id}"));
    }
    let b: [u8; 16] = std::array::from_fn(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap());
    Ok(Value { data: unsafe { std::mem::transmute::<[u8; 16], [u64; 2]>(b) }, ty: TYPE_UUID })
}

/// "osu.Game.Skinning.LegacySkin, osu.Game" -> "LegacySkin"
fn skin_type(info: &str) -> String {
    let class = info.split(',').next().unwrap_or_default();
    class.rsplit('.').next().unwrap_or_default().trim().to_string()
}

#[test]
fn uuid_format() {
    assert_eq!(skin_type("osu.Game.Skinning.LegacySkin, osu.Game"), "LegacySkin");
    assert_eq!(skin_type(""), "");
    let b: [u8; 16] = std::array::from_fn(|i| i as u8);
    assert_eq!(uuid_string(&b), "00010203-0405-0607-0809-0a0b0c0d0e0f");
}
