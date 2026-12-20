// No console window for the GUI; CLI mode re-attaches to the parent console.
#![windows_subsystem = "windows"]

mod collections;
mod collector;
mod download;
mod gui;
mod realm;

use collections::{Change, Collections};
use realm::{Db, Edit};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

const KEEP_BACKUPS: usize = 2;

fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")).unwrap_or_default())
}

/// lazer's data root: %APPDATA% on Windows, $XDG_DATA_HOME (~/.local/share) on Linux.
fn data_dir() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(env::var_os("APPDATA").unwrap_or_default())
    } else {
        env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"))
    }
}

fn config_base() -> PathBuf {
    if cfg!(windows) {
        data_dir()
    } else {
        env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"))
    }
}

/// Settings, backups and the webview's storage (tags).
pub fn config_dir() -> PathBuf {
    config_base().join("osu-tools")
}

/// Moves the folder of the old osu-skin-renamer name (and, through it, of the
/// Electron version) so the saved osu! folder, tags and backups carry over.
fn migrate_config_dir() {
    let (old, new) = (config_base().join("osu-skin-renamer"), config_dir());
    if old.is_dir() && !new.exists() {
        let _ = fs::rename(old, new);
    }
}

/// Finds client.realm: honours lazer's "change folder location" (storage.ini → FullPath)
/// and Flatpak lazer, else the default path.
fn default_db() -> PathBuf {
    let base = data_dir().join("osu");
    let mut candidates = Vec::new();
    if let Ok(ini) = fs::read_to_string(base.join("storage.ini")) {
        for line in ini.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "FullPath" {
                    candidates.push(PathBuf::from(v.trim()));
                }
            }
        }
    }
    candidates.push(base.clone());
    if cfg!(target_os = "linux") {
        candidates.push(home().join(".var/app/sh.ppy.osu/data/osu"));
    }
    let found = candidates.into_iter().find(|d| d.join("client.realm").exists());
    found.unwrap_or(base).join("client.realm")
}

/// Accepts the client.realm file or its folder; None = auto-detect.
pub fn resolve_db(p: Option<&str>) -> PathBuf {
    match p {
        None => default_db(),
        Some(p) if Path::new(p).is_dir() => Path::new(p).join("client.realm"),
        Some(p) => PathBuf::from(p),
    }
}

pub fn osu_is_running() -> bool {
    use std::process::Command;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq osu!.exe", "/FO", "CSV", "/NH"])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("osu!.exe"))
            .unwrap_or(false) // if tasklist fails, don't block — the backup still protects us
    }
    #[cfg(not(windows))]
    {
        Command::new("pgrep").args(["-x", "osu!"]).output().map(|o| o.status.success()).unwrap_or(false)
    }
}

/// Opens the db, refusing while osu! runs: lazer locks client.realm and
/// opening it then blocks forever. (Copies under other names skip the check.)
pub fn open_db(path: &Path) -> Result<Db, String> {
    check_db(path)?;
    Db::open(path)
}

pub fn open_collections(path: &Path) -> Result<Collections, String> {
    check_db(path)?;
    Collections::open(path)
}

fn check_db(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("osu! database not found: {}", path.display()));
    }
    if path.file_name().is_some_and(|n| n == "client.realm") && osu_is_running() {
        return Err("osu! is running — close it first, then try again.".into());
    }
    Ok(())
}

// ---- backups: client.realm.2026-11-20T12-34-56-789Z.bak ----

fn days_to_civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

fn civil_to_days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn stamp(ms: i64) -> String {
    let (y, mo, d) = days_to_civil(ms.div_euclid(86_400_000));
    let t = ms.rem_euclid(86_400_000);
    format!("{y:04}-{mo:02}-{d:02}T{:02}-{:02}-{:02}-{:03}Z", t / 3_600_000, t / 60_000 % 60, t / 1000 % 60, t % 1000)
}

fn parse_stamp(s: &str) -> Option<i64> {
    let n: Vec<i64> = s.strip_suffix('Z')?.split(['-', 'T']).map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [y, mo, d, h, mi, sec, ms] = n[..] else { return None };
    Some(civil_to_days(y, mo, d) * 86_400_000 + ((h * 60 + mi) * 60 + sec) * 1000 + ms)
}

fn backup_stamps(dir: &Path) -> Vec<(i64, PathBuf)> {
    let mut v: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let t = parse_stamp(name.strip_prefix("client.realm.")?.strip_suffix(".bak")?)?;
            Some((t, e.path()))
        })
        .collect();
    v.sort();
    v
}

/// One backup per 10-minute window (so a renaming session doesn't copy the
/// whole db each save), keeping only the newest few.
pub fn make_backup(db: &Path) -> Result<PathBuf, String> {
    let dir = config_dir().join("backups");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    if let Some((t, p)) = backup_stamps(&dir).pop() {
        if now - t < 10 * 60 * 1000 {
            return Ok(p);
        }
    }
    let dest = dir.join(format!("client.realm.{}.bak", stamp(now)));
    fs::copy(db, &dest).map_err(|e| format!("Backup failed: {e}"))?;
    let all = backup_stamps(&dir);
    for (_, p) in &all[..all.len().saturating_sub(KEEP_BACKUPS)] {
        let _ = fs::remove_file(p);
    }
    Ok(dest)
}

/// Backup, then apply edits in one transaction.
pub fn write_edits(db_path: &Path, edits: &[(String, Edit)]) -> Result<(Vec<(String, String)>, PathBuf), String> {
    let db = open_db(db_path)?; // checks osu! isn't running before we copy
    let backup = make_backup(db_path)?;
    Ok((db.apply(edits)?, backup))
}

/// Backup, then write collection changes in one transaction.
pub fn write_collections(db_path: &Path, changes: &[Change]) -> Result<(usize, PathBuf), String> {
    let db = open_collections(db_path)?;
    let backup = make_backup(db_path)?;
    Ok((db.apply(changes)?, backup))
}

/// Backup, then add a copy of a skin. Returns the new skin's ID.
pub fn duplicate_skin(db_path: &Path, id: &str, name: &str, creator: &str) -> Result<(String, PathBuf), String> {
    use sha2::{Digest, Sha256};
    let db = open_db(db_path)?;
    let backup = make_backup(db_path)?;
    let new_id = new_uuid(id);
    let hash: String = Sha256::digest(&new_id).iter().map(|b| format!("{b:02x}")).collect();
    db.duplicate(id, &new_id, name, creator, &hash)?;
    Ok((new_id, backup))
}

// ---- lazer's file store: <osu>/files/a/ab/abcdef… named by SHA-256 ----

pub fn blob_path(db: &Path, hash: &str) -> Option<PathBuf> {
    let ok = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| db.parent().unwrap_or(Path::new(".")).join("files").join(&hash[..1]).join(&hash[..2]).join(hash))
}

/// Writes bytes into the store (if not already there) and returns their hash.
pub fn store_blob(db: &Path, bytes: &[u8]) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    let path = blob_path(db, &hash).expect("sha256 hex is a valid hash");
    if !path.exists() {
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&path, bytes).map_err(|e| format!("Writing {}: {e}", path.display()))?;
    }
    Ok(hash)
}

/// Backup, store the new blobs, then repoint the skin's files in one transaction.
/// changes: (filename, Some(bytes) to replace/add | None to remove).
pub fn write_files(db_path: &Path, id: &str, changes: Vec<(String, Option<Vec<u8>>)>) -> Result<(usize, PathBuf), String> {
    let db = open_db(db_path)?;
    let backup = make_backup(db_path)?;
    let edits = changes
        .into_iter()
        .map(|(name, bytes)| Ok((name, bytes.map(|b| store_blob(db_path, &b)).transpose()?)))
        .collect::<Result<Vec<_>, String>>()?;
    Ok((db.set_files(id, &edits)?, backup))
}

// ---- CLI ----

const USAGE: &str = "osu-tools — run without arguments for the GUI. Commands:
  list                                    show all skins
  set --id <guid> [--name <text>] [--creator <text>]  edit a single skin
  duplicate --id <guid> [--name <text>]   copy a skin (default name: \"<old name> (copy)\")
  delete --id <guid>                      delete a single skin (soft delete)
  export [file]                           write GUID<TAB>name list (default names.tsv)
  apply [file] [--dry-run]                apply edited names.tsv
  rename --match <regex> --replace <txt>  regex bulk rename [--dry-run]
  collections                             list beatmap collections
  collections export [file]               write them as an osu!stable collection.db (default collection.db)
  collections import <file> [--dry-run]   merge a collection.db into lazer (same name = add to it)
  collections import <link> [--dry-run]   same, from an osu!Collector link (osucollector.com/collections/…)
  (--db <path> to target a different client.realm or osu! folder)";

fn cli(argv: Vec<String>) -> Result<(), String> {
    let mut pos = Vec::new();
    let (mut db, mut id, mut name, mut creator, mut re, mut rep, mut dry) = (None, None, None, None, None, None, false);
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dry-run" => dry = true,
            "--db" => db = it.next(),
            "--id" => id = it.next(),
            "--name" => name = it.next(),
            "--match" => re = it.next(),
            "--replace" => rep = it.next(),
            "--creator" => creator = it.next(),
            _ => pos.push(a),
        }
    }
    let db_path = resolve_db(db.as_deref());
    let file = || pos.get(1).cloned().unwrap_or_else(|| "names.tsv".into());

    if pos.first().map(String::as_str) == Some("collections") {
        return collections_cli(&pos[1..], &db_path, dry);
    }

    let edits: Vec<(String, Edit)> = match pos.first().map(String::as_str) {
        Some("list") => {
            let skins = open_db(&db_path)?.skins()?;
            println!("{} skins:\n", skins.len());
            for s in skins {
                let by = if s.creator.is_empty() { String::new() } else { format!("  (by {})", s.creator) };
                println!("  {}  {}{by}", s.id, s.name);
            }
            return Ok(());
        }
        Some("export") => {
            let skins = open_db(&db_path)?.skins()?;
            let mut out = String::from("# Edit the names in the second column, then run:  osu-tools apply\n");
            for s in &skins {
                out += &format!("{}\t{}\n", s.id, s.name);
            }
            fs::write(file(), out).map_err(|e| e.to_string())?;
            println!("Exported {} skins to {}", skins.len(), file());
            return Ok(());
        }
        Some("set") => {
            let (Some(id), true) = (id, name.is_some() || creator.is_some()) else {
                return Err("Usage: set --id <guid> [--name <text>] [--creator <text>]".into());
            };
            vec![(id, Edit::Update { name, creator })]
        }
        Some("duplicate") => {
            let Some(id) = id else { return Err("Usage: duplicate --id <guid> [--name <text>]".into()) };
            let skins = open_db(&db_path)?.skins()?;
            let src = skins.iter().find(|s| s.id.eq_ignore_ascii_case(&id)).ok_or(format!("No skin with ID {id}"))?;
            let name = name.unwrap_or_else(|| copy_name(&src.name, &skins));
            if dry {
                println!("  \"{}\"  copy ->  \"{name}\"\n\nDry run: NOT applied.", src.name);
                return Ok(());
            }
            let (new_id, backup) = duplicate_skin(&db_path, &src.id, &name, creator.as_deref().unwrap_or(&src.creator))?;
            println!("Backup: {}\n  \"{}\"  copied to  {new_id}  \"{name}\"", backup.display(), src.name);
            return Ok(());
        }
        Some("delete") => {
            let Some(id) = id else { return Err("Usage: delete --id <guid>".into()) };
            vec![(id, Edit::Delete)]
        }
        Some("apply") => {
            let text = fs::read_to_string(file()).map_err(|_| format!("File not found: {}  (run 'export' first)", file()))?;
            let wanted = parse_tsv(&text);
            let skins = open_db(&db_path)?.skins()?;
            plan(&skins, |s| wanted.iter().find(|(id, _)| id.eq_ignore_ascii_case(&s.id)).map(|(_, n)| n.clone()))
        }
        Some("rename") => {
            let (Some(re), Some(rep)) = (re, rep) else { return Err("Usage: rename --match <regex> --replace <text> [--dry-run]".into()) };
            let re = regex::Regex::new(&re).map_err(|e| e.to_string())?;
            let skins = open_db(&db_path)?.skins()?;
            plan(&skins, |s| re.is_match(&s.name).then(|| re.replace_all(&s.name, rep.as_str()).into_owned()))
        }
        _ => {
            println!("{USAGE}");
            return Ok(());
        }
    };

    if edits.is_empty() {
        println!("Nothing to change.");
        return Ok(());
    }
    if dry {
        for (id, e) in &edits {
            println!("  {id}  {}", describe(e));
        }
        println!("\nDry run: {} change(s) NOT applied.", edits.len());
        return Ok(());
    }
    let (done, backup) = write_edits(&db_path, &edits)?;
    println!("Backup: {}", backup.display());
    for (id, old_name) in &done {
        let (_, e) = edits.iter().find(|(e, _)| e.eq_ignore_ascii_case(id)).expect("done ids come from edits");
        println!("  \"{old_name}\"  {}", describe(e));
    }
    if done.len() != edits.len() {
        println!("{} id(s) not found.", edits.len() - done.len());
    }
    Ok(())
}

fn collections_cli(pos: &[String], db_path: &Path, dry: bool) -> Result<(), String> {
    let db = open_collections(db_path)?;
    let cols = db.list()?;
    match pos.first().map(String::as_str) {
        None | Some("list") => {
            let have: std::collections::HashSet<String> = db.beatmaps()?.into_iter().map(|b| b.md5).collect();
            println!("{} collections:\n", cols.len());
            for c in &cols {
                let missing = c.hashes.iter().filter(|h| !have.contains(*h)).count();
                let miss = if missing > 0 { format!(", {missing} missing") } else { String::new() };
                let n = c.hashes.len();
                println!("  {}  {}  ({n} map{}{miss})", c.id, c.name, if n == 1 { "" } else { "s" });
            }
        }
        Some("export") => {
            let file = pos.get(1).map_or("collection.db", String::as_str);
            let data: Vec<_> = cols.iter().map(|c| (c.name.clone(), c.hashes.clone())).collect();
            fs::write(file, collections::write_collection_db(&data)).map_err(|e| e.to_string())?;
            println!("Exported {} collections to {file}", cols.len());
        }
        Some("import") => {
            let file = pos.get(1).ok_or("Usage: collections import <collection.db or osu!Collector link> [--dry-run]")?;
            let imported = match collector::parse_link(file) {
                Some(id) => {
                    let name = collector::info(id)?["name"].as_str().unwrap_or_default().to_string();
                    vec![(name, collector::hashes(id)?)]
                }
                None => collections::read_collection_db(&fs::read(file).map_err(|e| format!("{file}: {e}"))?)?,
            };
            let changes = merge_import(&cols, imported);
            for c in &changes {
                if let Change::Upsert { id, name, hashes } = c {
                    let old = cols.iter().find(|c| &c.id == id).map_or(0, |c| c.hashes.len());
                    let what = if old == 0 && !cols.iter().any(|c| &c.id == id) { "new" } else { "add to" };
                    println!("  {what} \"{name}\": +{} map(s)", hashes.len() - old);
                }
            }
            if changes.is_empty() {
                println!("Nothing to import: every map is already in your collections.");
            } else if dry {
                println!("\nDry run: {} collection(s) NOT changed.", changes.len());
            } else {
                drop(db);
                let (n, backup) = write_collections(db_path, &changes)?;
                println!("Backup: {}\nImported into {n} collection(s).", backup.display());
            }
        }
        Some(other) => return Err(format!("Unknown collections command: {other}\n\n{USAGE}")),
    }
    Ok(())
}

/// Imported collections join an existing one with the same name, else become new
/// ones. Only collections that actually gain maps are returned.
fn merge_import(existing: &[collections::Collection], imported: Vec<(String, Vec<String>)>) -> Vec<Change> {
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new(); // id, name, hashes
    for (name, hashes) in imported {
        let slot = match out.iter().position(|(_, n, _)| *n == name) {
            Some(i) => i,
            None => {
                let (id, current) = match existing.iter().find(|c| c.name == name) {
                    Some(c) => (c.id.clone(), c.hashes.clone()),
                    None => (new_uuid(&name), Vec::new()),
                };
                out.push((id, name, current));
                out.len() - 1
            }
        };
        let list = &mut out[slot].2;
        let mut have: std::collections::HashSet<String> = list.iter().map(|h| h.to_ascii_lowercase()).collect();
        list.extend(hashes.into_iter().filter(|h| have.insert(h.to_ascii_lowercase())));
    }
    out.into_iter()
        .filter(|(id, _, hashes)| existing.iter().find(|c| &c.id == id).map_or(true, |c| c.hashes.len() != hashes.len()))
        .map(|(id, name, hashes)| Change::Upsert { id, name, hashes })
        .collect()
}

/// Random-enough version-4 UUID without pulling in a crate.
fn new_uuid(seed: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let d = Sha256::digest(format!("{t}/{}/{}/{seed}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let mut b: [u8; 16] = d[..16].try_into().unwrap();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// GUID <TAB> name lines; '#' comments and blank lines skipped.
fn parse_tsv(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, n)| (id.trim().to_string(), n.trim().to_string()))
        .filter(|(id, n)| !id.is_empty() && !n.is_empty())
        .collect()
}

fn plan(skins: &[realm::Skin], new_name: impl Fn(&realm::Skin) -> Option<String>) -> Vec<(String, Edit)> {
    skins
        .iter()
        .filter_map(|s| new_name(s).filter(|n| !n.is_empty() && *n != s.name).map(|n| (s.id.clone(), rename(n))))
        .collect()
}

/// "X (copy)", then "X (copy) (2)", … (the GUI names copies the same way).
fn copy_name(name: &str, skins: &[realm::Skin]) -> String {
    let base = format!("{name} (copy)");
    let taken = |n: &str| skins.iter().any(|s| s.name == n);
    if !taken(&base) {
        return base;
    }
    (2..).map(|i| format!("{base} ({i})")).find(|n| !taken(n)).unwrap()
}

fn rename(name: String) -> Edit {
    Edit::Update { name: Some(name), creator: None }
}

fn describe(e: &Edit) -> String {
    match e {
        Edit::Update { name, creator } => {
            let mut parts = Vec::new();
            if let Some(n) = name {
                parts.push(format!("->  \"{n}\""));
            }
            if let Some(c) = creator {
                parts.push(format!("creator -> \"{c}\""));
            }
            parts.join("  ")
        }
        Edit::Delete => "deleted (osu! removes it on next start)".into(),
    }
}

fn main() {
    migrate_config_dir();
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return gui::run();
    }
    #[cfg(windows)]
    {
        extern "system" {
            fn AttachConsole(pid: u32) -> i32;
        }
        unsafe { AttachConsole(u32::MAX) }; // ATTACH_PARENT_PROCESS
    }
    if let Err(e) = cli(args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[test]
fn backup_stamp_roundtrip() {
    for ms in [0, 1_763_640_896_789, 951_782_400_000 /* 2000-02-29 */] {
        assert_eq!(parse_stamp(&stamp(ms)), Some(ms));
    }
    assert_eq!(stamp(1_763_640_896_789), "2025-11-20T12-14-56-789Z");
    assert_eq!(parse_tsv("# c\nab\tNew \n\nx\t \nnotab"), vec![("ab".into(), "New".into())]);
}

/// Round-trips sprite edits on a COPY of a real client.realm:
/// OSR_TEST_DB=path/to/copy.realm cargo test --release -- --ignored
#[test]
#[ignore]
fn sprite_edit_roundtrip() {
    let db_path = PathBuf::from(env::var("OSR_TEST_DB").expect("set OSR_TEST_DB to a copy of client.realm"));
    assert_ne!(db_path.file_name().unwrap(), "client.realm", "use a copy, not the live db");
    let id = {
        let db = Db::open(&db_path).unwrap();
        let skins = db.skins().unwrap();
        skins.into_iter().find(|s| !db.files(&s.id).unwrap().is_empty()).expect("a skin with files").id
    };
    let before = Db::open(&db_path).unwrap().files(&id).unwrap();
    let (first, _) = before[0].clone();
    let changes = vec![
        (first.to_uppercase(), Some(b"replaced".to_vec())), // case-insensitive match → replace
        ("zz-new.png".into(), Some(b"added".to_vec())),
    ];
    let h = |b: &[u8]| store_blob(&db_path, b).unwrap();
    Db::open(&db_path).unwrap().set_files(&id, &changes.iter().map(|(n, b)| (n.clone(), b.as_deref().map(h))).collect::<Vec<_>>()).unwrap();
    let after = Db::open(&db_path).unwrap().files(&id).unwrap();
    assert_eq!(after.len(), before.len() + 1);
    assert!(after.contains(&(first.clone(), h(b"replaced"))));
    assert!(after.contains(&("zz-new.png".into(), h(b"added"))));
    Db::open(&db_path).unwrap().set_files(&id, &[("zz-new.png".into(), None)]).unwrap();
    assert_eq!(Db::open(&db_path).unwrap().files(&id).unwrap().len(), before.len());
}

#[test]
fn duplicate_is_independent() {
    let dir = env::temp_dir().join(format!("osr-dup-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.realm");
    collections::tests::make_test_realm(&path);
    let id = collections::tests::TEST_SKIN;
    let (a, b, c) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
    let copy = new_uuid(id);

    let db = Db::open(&path).unwrap();
    db.set_files(id, &[("skin.ini".into(), Some(a.clone())), ("taiko/hit0.png".into(), Some(b.clone()))]).unwrap();
    let original = db.files(id).unwrap();
    assert_eq!(original.len(), 2);
    db.duplicate(id, &copy, "Copy", "Me", "unique").unwrap();
    drop(db);

    let db = Db::open(&path).unwrap();
    let skins = db.skins().unwrap();
    assert_eq!(skins.len(), 3);
    let s = skins.iter().find(|s| s.id == copy).unwrap();
    assert_eq!((s.name.as_str(), s.creator.as_str(), s.ty.as_str()), ("Copy", "Me", "LegacySkin"));
    assert_eq!(db.files(&copy).unwrap(), original);

    // Editing or deleting one leaves the other alone.
    db.set_files(&copy, &[("skin.ini".into(), Some(c.clone())), ("taiko/hit0.png".into(), None)]).unwrap();
    assert_eq!(db.files(id).unwrap(), original);
    assert_eq!(db.files(&copy).unwrap(), [("skin.ini".to_string(), c)]);
    db.apply(&[(id.into(), Edit::Delete)]).unwrap();
    assert_eq!(db.files(&copy).unwrap().len(), 1);

    // Unknown source or an ID that's already taken changes nothing.
    assert!(db.duplicate(&new_uuid("x"), &new_uuid("y"), "n", "", "h").is_err());
    assert!(db.duplicate(&copy, &copy, "n", "", "h").is_err());
    let skins = db.skins().unwrap();
    assert_eq!(skins.len(), 2);
    assert_eq!(copy_name("Whitecat", &skins), "Whitecat (copy)");
    drop(db);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn import_merges_by_name() {
    let existing = vec![collections::Collection { id: "id-a".into(), name: "A".into(), hashes: vec!["1".into()], modified: 0 }];
    let changes = merge_import(&existing, vec![
        ("A".into(), vec!["1".into(), "2".into()]),
        ("B".into(), vec!["3".into()]),
        ("B".into(), vec!["3".into(), "4".into()]),
        ("A".into(), vec![]),
    ]);
    let got: Vec<_> = changes
        .iter()
        .map(|c| match c {
            Change::Upsert { id, name, hashes } => (id.len(), name.clone(), hashes.join(",")),
            Change::Delete { .. } => unreachable!(),
        })
        .collect();
    assert_eq!(got, vec![(4, "A".to_string(), "1,2".to_string()), (36, "B".to_string(), "3,4".to_string())]);
    assert!(merge_import(&existing, vec![("A".into(), vec!["1".into()])]).is_empty());
    assert_ne!(new_uuid("x"), new_uuid("x"));
}

#[test]
fn blob_store() {
    let dir = env::temp_dir().join(format!("osr-blob-test-{}", std::process::id()));
    let db = dir.join("client.realm");
    let h = store_blob(&db, b"abc").unwrap();
    assert_eq!(h, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(fs::read(dir.join("files/b/ba").join(&h)).unwrap(), b"abc");
    assert!(blob_path(&db, "../../evil").is_none());
    let _ = fs::remove_dir_all(dir);
}
