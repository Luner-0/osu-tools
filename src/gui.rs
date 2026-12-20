//! Native window + system webview (WebView2 / WebKitGTK) showing index.html.
//! The page calls `window.ipc.postMessage({id, cmd, args})`; replies go back
//! through `__reply(id, ok, value)`.

use crate::collections::{self, Beatmap, Change};
use crate::realm::Edit;
use crate::{blob_path, config_dir, duplicate_skin, open_collections, open_db, resolve_db, write_collections, write_edits, write_files};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;
use base64::Engine;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::fs;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use wry::http::Response;
use wry::{WebContext, WebViewBuilder};

const INDEX_HTML: &str = include_str!("index.html");
const COLLECTIONS_JS: &str = include_str!("collections.js");

fn load_config() -> Value {
    fs::read_to_string(config_dir().join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn osu_folder() -> Option<String> {
    load_config()["osuFolder"].as_str().map(String::from)
}

/// Installed beatmaps, read once and kept until client.realm changes on disk
/// (our own collection saves don't count: they never touch beatmaps).
struct Index {
    path: PathBuf,
    mtime: Option<SystemTime>,
    maps: Vec<Beatmap>,
    by_md5: HashMap<String, usize>,
}

/// Messages into the event loop: an IPC request from the page, or script to
/// run in the page (from background jobs).
enum UserEvent {
    Ipc(String),
    Eval(String),
}

thread_local! {
    static INDEX: RefCell<Option<Index>> = const { RefCell::new(None) };
    static PROXY: RefCell<Option<EventLoopProxy<UserEvent>>> = const { RefCell::new(None) };
}

fn db_mtime(p: &std::path::Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn with_index<T>(db: &std::path::Path, f: impl FnOnce(&Index) -> T) -> Result<T, String> {
    INDEX.with(|cell| {
        let mut slot = cell.borrow_mut();
        let fresh = slot.as_ref().is_some_and(|i| i.path == db && i.mtime == db_mtime(db));
        if !fresh {
            let maps = open_collections(db)?.beatmaps()?;
            let by_md5 = maps.iter().enumerate().map(|(i, b)| (b.md5.to_ascii_lowercase(), i)).collect();
            *slot = Some(Index { path: db.to_path_buf(), mtime: db_mtime(db), maps, by_md5 });
        }
        Ok(f(slot.as_ref().unwrap()))
    })
}

fn map_json(b: &Beatmap) -> Value {
    json!({
        "md5": b.md5, "artist": b.artist, "title": b.title, "diff": b.diff, "mapper": b.mapper,
        "stars": (b.stars * 100.0).round() / 100.0, "mode": b.mode, "status": collections::status_name(b.status),
        "mapId": b.map_id, "setId": b.set_id, "length": (b.length / 1000.0).round(),
    })
}

fn pairs(v: &Value) -> Result<Vec<(String, Vec<String>)>, String> {
    v.as_array()
        .ok_or("bad collection list")?
        .iter()
        .map(|c| Ok((c["name"].as_str().ok_or("bad collection name")?.to_string(), strings(&c["hashes"])?)))
        .collect()
}

fn strings(v: &Value) -> Result<Vec<String>, String> {
    v.as_array().ok_or("expected a list")?.iter().map(|h| h.as_str().map(String::from).ok_or("expected text".into())).collect()
}

fn parsed_db(file: &str, bytes: &[u8]) -> Result<Vec<Value>, String> {
    let cols = collections::read_collection_db(bytes).map_err(|e| format!("{file}: {e}"))?;
    Ok(cols.into_iter().map(|(name, hashes)| json!({"file": file, "name": name, "hashes": hashes})).collect())
}

/// osu!stable's folder (where its collection.db lives), if installed in the default place.
fn stable_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("osu!");
    dir.join("collection.db").exists().then_some(dir)
}

fn save_dialog(window: &Window, title: &str, name: &str, filter: (&str, &[&str])) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).set_file_name(name).add_filter(filter.0, filter.1).set_parent(window).save_file()
}

fn handle(cmd: &str, args: &Value, window: &Window) -> Result<Value, String> {
    let db = || resolve_db(osu_folder().as_deref());
    match cmd {
        "list" => {
            let skins = open_db(&db())?.skins()?;
            Ok(skins.iter().map(|s| json!({"id": s.id, "name": s.name, "creator": s.creator, "type": s.ty})).collect())
        }
        "getFolder" => Ok(json!(osu_folder())),
        "chooseFolder" => {
            let mut cfg = load_config();
            let mut dlg = rfd::FileDialog::new()
                .set_title("Choose your osu! data folder (the one containing client.realm)")
                .set_parent(window);
            if let Some(f) = osu_folder() {
                dlg = dlg.set_directory(f);
            }
            let Some(dir) = dlg.pick_folder() else { return Ok(Value::Null) };
            if !dir.join("client.realm").exists() {
                return Err(format!(
                    "No client.realm in \"{}\". Pick the osu! data folder: the one with client.realm, files/ and storage.ini in it.",
                    dir.display()
                ));
            }
            cfg["osuFolder"] = json!(dir.to_string_lossy());
            fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
            fs::write(config_dir().join("config.json"), serde_json::to_string_pretty(&cfg).unwrap())
                .map_err(|e| e.to_string())?;
            Ok(cfg["osuFolder"].clone())
        }
        // One transaction + one backup for all pending renames.
        "save" => {
            let edits: Vec<_> = args[0]
                .as_array()
                .ok_or("bad save request")?
                .iter()
                .filter_map(|r| {
                    let field = |k: &str| r[k].as_str().map(String::from);
                    Some((field("id")?, Edit::Update { name: field("name"), creator: field("creator") }))
                })
                .collect();
            let (done, backup) = write_edits(&db(), &edits)?;
            Ok(json!({"renamed": done.len(), "backup": backup}))
        }
        "delete" => {
            let id = args[0].as_str().ok_or("bad delete request")?.to_string();
            let (done, backup) = write_edits(&db(), &[(id.clone(), Edit::Delete)])?;
            let (_, name) = done.into_iter().next().ok_or(format!("No skin with ID {id}"))?;
            Ok(json!({"name": name, "backup": backup}))
        }
        // args: id, name and creator for the copy.
        "duplicate" => {
            let (id, backup) = duplicate_skin(&db(), str_arg(args, 0)?, str_arg(args, 1)?, str_arg(args, 2)?)?;
            Ok(json!({"id": id, "backup": backup}))
        }
        // ---- sprite editor ----
        "files" => {
            let files = open_db(&db())?.files(str_arg(args, 0)?)?;
            Ok(files.iter().map(|(name, hash)| json!({"name": name, "hash": hash})).collect())
        }
        // args: id, [{name, data: base64 | null}] — null removes the file.
        "saveFiles" => {
            let changes = args[1]
                .as_array()
                .ok_or("bad saveFiles request")?
                .iter()
                .map(|c| {
                    let name = c["name"].as_str().ok_or("bad file name")?.to_string();
                    Ok((name, c["data"].as_str().map(b64_decode).transpose()?))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let (n, backup) = write_files(&db(), str_arg(args, 0)?, changes)?;
            Ok(json!({"changed": n, "backup": backup}))
        }
        // args: skin id, filename, hash, staged base64 or null. Copies the file
        // to an edit folder and opens it in the default app; the page then
        // polls readIfChanged to pick up every save.
        "openExternal" => {
            let name = str_arg(args, 1)?;
            if name.split(['/', '\\']).any(|p| p.is_empty() || p == "..") {
                return Err(format!("Can't open \"{name}\" outside the edit folder"));
            }
            let bytes = skin_file_bytes(&db(), str_arg(args, 2)?, args[3].as_str())?;
            // Rebuild skin subfolders ("taiko/x.png") with native separators for explorer.
            let path = name.split(['/', '\\']).fold(edit_dir().join(str_arg(args, 0)?), |p, part| p.join(part));
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            fs::write(&path, bytes).map_err(|e| e.to_string())?;
            open_in_default_app(&path)?;
            Ok(json!({"path": path, "mtime": mtime_ms(&path)}))
        }
        // args: filename, hash, staged base64 or null → saved path, or null when cancelled.
        "downloadFile" => {
            let bytes = skin_file_bytes(&db(), str_arg(args, 1)?, args[2].as_str())?;
            let name = download_name(str_arg(args, 0)?);
            let ext = name.rsplit_once('.').map_or("*", |(_, e)| e);
            let Some(path) = save_dialog(window, "Download file", &name, (&format!("{} file", ext.to_uppercase()), &[ext])) else {
                return Ok(Value::Null);
            };
            fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(json!(path))
        }
        // args: path, last mtime. Returns {mtime, data} once the file has
        // changed and sat still for a moment (editors may write in chunks).
        "readIfChanged" => {
            let path = std::path::PathBuf::from(str_arg(args, 0)?);
            if !path.starts_with(edit_dir()) {
                return Err("not an edit file".into());
            }
            let (m, since) = (mtime_ms(&path), args[1].as_i64().unwrap_or(0));
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
            if m <= since || now - m < 400 {
                return Ok(Value::Null);
            }
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            Ok(json!({"mtime": m, "data": base64::engine::general_purpose::STANDARD.encode(bytes)}))
        }
        // ---- collections ----
        "collections" => {
            let cols = open_collections(&db())?.list()?;
            Ok(cols.iter().map(|c| json!({"id": c.id, "name": c.name, "hashes": c.hashes, "modified": c.modified})).collect())
        }
        // args: [md5…] → {md5: beatmap} for the ones that are installed.
        "beatmapInfo" => {
            let hashes = strings(&args[0])?;
            with_index(&db(), |ix| {
                let found: serde_json::Map<String, Value> = hashes
                    .iter()
                    .filter_map(|h| ix.by_md5.get(&h.to_ascii_lowercase()).map(|&i| (h.clone(), map_json(&ix.maps[i]))))
                    .collect();
                Value::Object(found)
            })
        }
        // args: query, limit → {total, maps: [first `limit` matches]}
        "searchBeatmaps" => {
            let (q, limit) = (str_arg(args, 0)?, args[1].as_u64().unwrap_or(500) as usize);
            with_index(&db(), |ix| {
                let hits: Vec<&Beatmap> = ix.maps.iter().filter(|b| collections::matches(b, q)).collect();
                json!({"total": hits.len(), "maps": hits.iter().take(limit).map(|b| map_json(b)).collect::<Vec<_>>(),
                       "all": if hits.len() <= 20_000 { json!(hits.iter().map(|b| &b.md5).collect::<Vec<_>>()) } else { Value::Null }})
            })
        }
        "allHashes" => with_index(&db(), |ix| json!(ix.maps.iter().map(|b| &b.md5).collect::<Vec<_>>())),
        // args: [{id, name, hashes} | {id, delete: true}] — one transaction + one backup.
        "saveCollections" => {
            let changes = args[0]
                .as_array()
                .ok_or("bad saveCollections request")?
                .iter()
                .map(|c| {
                    let id = c["id"].as_str().ok_or("missing collection id")?.to_string();
                    if c["delete"].as_bool() == Some(true) {
                        return Ok(Change::Delete { id });
                    }
                    let name = c["name"].as_str().ok_or("missing collection name")?.to_string();
                    Ok(Change::Upsert { id, name, hashes: strings(&c["hashes"])? })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let path = db();
            let before = db_mtime(&path);
            let (n, backup) = write_collections(&path, &changes)?;
            INDEX.with(|cell| {
                if let Some(ix) = cell.borrow_mut().as_mut().filter(|ix| ix.path == path && ix.mtime == before) {
                    ix.mtime = db_mtime(&path);
                }
            });
            Ok(json!({"changed": n, "backup": backup}))
        }
        // Picks a stable collection.db → [{name, hashes}], or null when cancelled.
        // Picks one or more collection.db files → [{file, name, hashes}], or null when cancelled.
        "importCollectionDb" => {
            let mut dlg = rfd::FileDialog::new()
                .set_title("Choose collection.db files to import")
                .add_filter("osu! collections", &["db"])
                .set_parent(window);
            if let Some(dir) = stable_dir() {
                dlg = dlg.set_directory(dir);
            }
            let Some(files) = dlg.pick_files() else { return Ok(Value::Null) };
            let mut out = Vec::new();
            for file in files {
                let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                out.extend(parsed_db(&name, &bytes)?);
            }
            Ok(json!(out))
        }
        // A collection.db dropped on the window: args file name, base64 → [{file, name, hashes}].
        "parseCollectionDb" => {
            let name = str_arg(args, 0)?;
            Ok(json!(parsed_db(name, &b64_decode(str_arg(args, 1)?)?)?))
        }
        // args: [{name, hashes}], suggested file name → saved path or null.
        "exportCollectionDb" => {
            let cols = pairs(&args[0])?;
            let Some(path) = save_dialog(window, "Export as collection.db", str_arg(args, 1)?, ("osu! collections", &["db"])) else {
                return Ok(Value::Null);
            };
            fs::write(&path, collections::write_collection_db(&cols)).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(json!(path))
        }
        // args: suggested file name, text → saved path or null.
        "saveText" => {
            let Some(path) = save_dialog(window, "Save list", str_arg(args, 0)?, ("Text", &["txt"])) else { return Ok(Value::Null) };
            fs::write(&path, str_arg(args, 1)?).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(json!(path))
        }
        // args: [md5…] → starts a background download; the page gets __dlEvent(event) calls.
        "downloadMaps" => {
            let proxy = PROXY.with(|p| p.borrow().clone()).ok_or("no event loop")?;
            crate::download::start(strings(&args[0])?, move |ev| {
                let _ = proxy.send_event(UserEvent::Eval(format!("__dlEvent({ev})")));
            })?;
            Ok(Value::Null)
        }
        "cancelDownload" => {
            crate::download::cancel();
            Ok(Value::Null)
        }
        "openDownloads" => crate::download::open_folder().map(|_| Value::Null),
        "downloadQueue" => Ok(json!(crate::download::queued())),
        // Hands all waiting downloads to osu! (starts it if it isn't open) → how many.
        "importDownloads" => crate::download::import_queued().map(|n| json!(n)),
        "openCollectorPage" => {
            open_url(&crate::collector::page_url(args[0].as_i64().ok_or("bad collection id")?))?;
            Ok(Value::Null)
        }
        // Beatmap pages only, never arbitrary URLs.
        "openBeatmapPage" => {
            let (set, map) = (args[0].as_i64().unwrap_or(0), args[1].as_i64().unwrap_or(0));
            if set <= 0 {
                return Err("This beatmap isn't on the osu! website.".into());
            }
            let url = if map > 0 { format!("https://osu.ppy.sh/beatmapsets/{set}#{map}") } else { format!("https://osu.ppy.sh/beatmapsets/{set}") };
            open_url(&url)?;
            Ok(Value::Null)
        }
        _ => Err(format!("unknown command {cmd}")),
    }
}

/// osu!Collector requests. They wait on the network, so they run on their own
/// thread instead of in `handle`, which would freeze the window.
fn handle_collector(cmd: &str, args: &Value) -> Result<Value, String> {
    use crate::collector;
    let id = || args[0].as_i64().ok_or("bad collection id");
    match cmd {
        // args: kind, search text or link, cursor or null → {collections, next}
        "collector.list" => collector::list(str_arg(args, 0)?, str_arg(args, 1)?, args[2].as_i64()),
        // args: id → [beatmap…] with names
        "collector.maps" => collector::maps(id()?),
        // args: id → [md5…] from the site's collection.db
        "collector.hashes" => collector::hashes(id()?).map(|h| json!(h)),
        _ => Err(format!("unknown command {cmd}")),
    }
}

fn reply_script(id: &Value, result: Result<Value, String>) -> String {
    let (ok, val) = match result {
        Ok(v) => (true, v),
        Err(e) => (false, json!(e)),
    };
    format!("__reply({id},{ok},{val})")
}

fn str_arg(args: &Value, i: usize) -> Result<&str, String> {
    args[i].as_str().ok_or_else(|| format!("missing argument {i}"))
}

fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| e.to_string())
}

/// A skin file's current bytes: the staged (unsaved) version if there is one,
/// else the blob from lazer's store.
fn skin_file_bytes(db: &std::path::Path, hash: &str, staged: Option<&str>) -> Result<Vec<u8>, String> {
    if let Some(b64) = staged {
        return b64_decode(b64);
    }
    let src = blob_path(db, hash).ok_or("bad hash")?;
    fs::read(&src).map_err(|e| format!("Reading {}: {e}", src.display()))
}

/// "taiko/hit0.png" → "hit0.png", without characters Windows' save dialog rejects.
fn download_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    base.chars().map(|c| if c.is_control() || r#":*?"<>|"#.contains(c) { '_' } else { c }).collect()
}

#[test]
fn download_names() {
    assert_eq!(download_name("cursortrail.png"), "cursortrail.png");
    assert_eq!(download_name("taiko/a\\hit0@2x.png"), "hit0@2x.png");
    assert_eq!(download_name("a?b:c.wav"), "a_b_c.wav");
}

fn edit_dir() -> std::path::PathBuf {
    config_dir().join("edit")
}

fn mtime_ms(p: &std::path::Path) -> i64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

fn open_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    let r = {
        use std::os::windows::process::CommandExt;
        // rundll32 hands the URL to the default browser without a console window.
        std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).creation_flags(0x0800_0000).spawn()
    };
    #[cfg(not(windows))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    r.map(drop).map_err(|e| format!("Couldn't open {url}: {e}"))
}

fn open_in_default_app(path: &std::path::Path) -> Result<(), String> {
    let opener = if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener).arg(path).spawn().map(drop).map_err(|e| format!("Couldn't open {}: {e}", path.display()))
}

/// app://localhost/file/<hash>/<name> serves a skin file from lazer's store
/// (for thumbnails); everything else is the page.
fn serve(path: &str) -> Response<Cow<'static, [u8]>> {
    let file = path.strip_prefix("/file/").and_then(|rest| {
        let (hash, name) = rest.split_once('/')?;
        let bytes = fs::read(blob_path(&resolve_db(osu_folder().as_deref()), hash)?).ok()?;
        let ext = name.rsplit('.').next()?.to_ascii_lowercase();
        let ty = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "wav" => "audio/wav",
            "ogg" => "audio/ogg",
            "mp3" => "audio/mpeg",
            _ => "application/octet-stream",
        };
        Some((bytes, ty))
    });
    let (body, ty) = match file {
        Some((b, ty)) => (Cow::Owned(b), ty),
        None if path == "/collections.js" => (Cow::Borrowed(COLLECTIONS_JS.as_bytes()), "text/javascript; charset=utf-8"),
        None => (Cow::Borrowed(INDEX_HTML.as_bytes()), "text/html; charset=utf-8"),
    };
    Response::builder().header("Content-Type", ty).body(body).unwrap()
}

/// Window / taskbar icon: from the exe's resources on Windows (all sizes),
/// from a 64×64 RGBA copy elsewhere. Made from assets/icon.svg.
fn app_icon() -> Option<tao::window::Icon> {
    #[cfg(windows)]
    {
        use tao::platform::windows::IconExtWindows;
        tao::window::Icon::from_resource(1, None).ok()
    }
    #[cfg(not(windows))]
    {
        tao::window::Icon::from_rgba(include_bytes!("../assets/icon-64.rgba").to_vec(), 64, 64).ok()
    }
}

pub fn run() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    PROXY.with(|p| *p.borrow_mut() = Some(event_loop.create_proxy()));
    let window = WindowBuilder::new()
        .with_title("osu! tools")
        .with_inner_size(LogicalSize::new(960.0, 720.0))
        .with_window_icon(app_icon())
        .build(&event_loop)
        .expect("create window");

    // Keeps localStorage (tags) in our config dir instead of next to the exe.
    let mut ctx = WebContext::new(Some(config_dir().join("webview")));
    let builder = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_custom_protocol("app".into(), |_, req| serve(req.uri().path()))
        .with_url("app://localhost/")
        .with_background_color((0x0f, 0x10, 0x12, 0xff))
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(UserEvent::Ipc(req.into_body()));
        });
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window).expect("create webview");
    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().unwrap()).expect("create webview")
    };

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            // The page asks to confirm if there are unsaved renames, then sends "quit".
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                let _ = webview.evaluate_script("__tryClose()");
            }
            Event::UserEvent(UserEvent::Eval(script)) => {
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::Ipc(msg)) => {
                let req: Value = serde_json::from_str(&msg).unwrap_or_default();
                let cmd = req["cmd"].as_str().unwrap_or_default();
                if cmd == "quit" {
                    *flow = ControlFlow::Exit;
                    return;
                }
                if cmd.starts_with("collector.") {
                    if let Some(proxy) = PROXY.with(|p| p.borrow().clone()) {
                        std::thread::spawn(move || {
                            let result = handle_collector(req["cmd"].as_str().unwrap_or_default(), &req["args"]);
                            let _ = proxy.send_event(UserEvent::Eval(reply_script(&req["id"], result)));
                        });
                    }
                    return;
                }
                let result = handle(cmd, &req["args"], &window);
                let _ = webview.evaluate_script(&reply_script(&req["id"], result));
            }
            _ => {}
        }
    });
}
