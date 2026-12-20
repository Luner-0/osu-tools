//! Browses the public collections on osu!Collector (https://osucollector.com)
//! and fetches them as the collection.db files the site offers for download.
//! Read-only and without an account. One request per thing the user opens:
//! nothing is fetched ahead or in bulk.

use serde_json::{json, Value};

const SITE: &str = "https://osucollector.com";
/// The biggest collections (80,000 maps) have about 40 MB of map details.
const MAX_BODY: u64 = 96 * 1024 * 1024;

fn get(path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let req = crate::download::agent().get(format!("{SITE}/api/collections/{path}"));
    let res = query.iter().fold(req, |r, (k, v)| r.query(k, v)).call();
    match res {
        Ok(mut r) => r.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(|e| format!("osu!Collector: {e}")),
        Err(ureq::Error::StatusCode(404)) => Err("This collection isn't on osu!Collector (anymore).".into()),
        Err(ureq::Error::StatusCode(429)) => Err("osu!Collector says: too many requests. Try again in a minute.".into()),
        Err(ureq::Error::StatusCode(n)) => Err(format!("osu!Collector answered with error {n}. Try again later.")),
        Err(e) => Err(format!("Couldn't reach osu!Collector: {e}")),
    }
}

fn get_json(path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    serde_json::from_slice(&get(path, query)?).map_err(|_| "osu!Collector sent an unexpected answer.".into())
}

/// Collection ID in an osu!Collector link ("osucollector.com/collections/44/speed-practice").
pub fn parse_link(s: &str) -> Option<i64> {
    let rest = s.trim().trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
    let rest = rest.strip_prefix("osucollector.com/collections/")?;
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

pub fn page_url(id: i64) -> String {
    format!("{SITE}/collections/{id}")
}

/// The parts of a collection shown in the list.
fn summary(c: &Value) -> Value {
    json!({
        "id": c["id"].as_i64().unwrap_or(0),
        "name": c["name"].as_str().unwrap_or("").trim(),
        "by": c["uploader"]["username"].as_str().unwrap_or(""),
        "desc": c["description"].as_str().unwrap_or("").trim(),
        "maps": c["beatmapCount"].as_i64().unwrap_or(0),
        "favs": c["favourites"].as_i64().unwrap_or(0),
        "updated": c["dateLastModified"]["_seconds"].as_i64().unwrap_or(0),
    })
}

/// One page of collections → {collections, next: cursor or null}. `kind` is
/// "recent" or a popularity range (today, week, month, year, alltime); a
/// non-empty `search` wins over it, and may also be a link to one collection.
pub fn list(kind: &str, search: &str, cursor: Option<i64>) -> Result<Value, String> {
    let search = search.trim();
    if let Some(id) = parse_link(search) {
        return Ok(json!({"collections": [info(id)?], "next": null}));
    }
    let cursor = cursor.map(|c| c.to_string());
    let mut query = vec![("perPage", "50")];
    let path = match kind {
        _ if !search.is_empty() => {
            query.push(("search", search));
            "search"
        }
        "recent" => "recent",
        _ => {
            query.push(("range", kind));
            "popularv2"
        }
    };
    if let Some(c) = &cursor {
        query.push(("cursor", c));
    }
    let v = get_json(path, &query)?;
    let cols = v["collections"].as_array().ok_or("osu!Collector sent an unexpected answer.")?;
    let next = if v["hasMore"].as_bool() == Some(true) { v["nextPageCursor"].clone() } else { Value::Null };
    Ok(json!({"collections": cols.iter().map(summary).collect::<Vec<_>>(), "next": next}))
}

/// Name, uploader etc. of one collection.
pub fn info(id: i64) -> Result<Value, String> {
    Ok(summary(&get_json(&id.to_string(), &[])?))
}

/// The maps in a collection with names, in the shape gui.rs uses for installed ones.
pub fn maps(id: i64) -> Result<Value, String> {
    Ok(map_rows(&get_json(&format!("{id}/beatmapsv3"), &[])?))
}

fn map_rows(v: &Value) -> Value {
    let list = |k: &str| v[k].as_array().map_or(&[][..], Vec::as_slice);
    let sets: std::collections::HashMap<i64, &Value> = list("beatmapsets").iter().filter_map(|s| Some((s["id"].as_i64()?, s))).collect();
    list("beatmaps")
        .iter()
        .map(|m| {
            let set_id = m["beatmapset_id"].as_i64().unwrap_or(0);
            let set = sets.get(&set_id).copied().unwrap_or(&Value::Null);
            let text = |v: &Value| v.as_str().unwrap_or("").to_string();
            json!({
                "md5": text(&m["checksum"]), "artist": text(&set["artist"]), "title": text(&set["title"]), "diff": text(&m["version"]),
                "mapper": text(&set["creator"]), "stars": m["difficulty_rating"].as_f64().unwrap_or(0.0), "mode": text(&m["mode"]),
                "status": text(&m["status"]), "mapId": m["id"].as_i64().unwrap_or(0), "setId": set_id,
            })
        })
        .collect()
}

/// Downloads a collection's collection.db → its map hashes.
pub fn hashes(id: i64) -> Result<Vec<String>, String> {
    let db = get(&format!("{id}/collectionDb/export"), &[])?;
    Ok(crate::collections::read_collection_db(&db)?.into_iter().flat_map(|(_, h)| h).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(parse_link("https://osucollector.com/collections/44/speed-practice"), Some(44));
        assert_eq!(parse_link(" osucollector.com/collections/2213?x=1 "), Some(2213));
        assert_eq!(parse_link("https://www.osucollector.com/collections/7"), Some(7));
        for no in ["44", "stream", "collection.db", "https://osucollector.com/collections/", "https://example.com/osucollector.com/collections/44"] {
            assert_eq!(parse_link(no), None, "{no}");
        }
    }

    #[test]
    fn answers() {
        let c = summary(&json!({"id": 1, "name": " A ", "uploader": {"username": "x"}, "beatmapCount": 3, "favourites": null, "dateLastModified": {"_seconds": 5}}));
        assert_eq!(c, json!({"id": 1, "name": "A", "by": "x", "desc": "", "maps": 3, "favs": 0, "updated": 5}));
        let rows = map_rows(&json!({
            "beatmaps": [{"id": 9, "beatmapset_id": 2, "checksum": "ab", "version": "Hard", "mode": "osu", "difficulty_rating": 5.4, "status": "ranked"},
                         {"id": 8, "beatmapset_id": 404, "checksum": "cd"}],
            "beatmapsets": [{"id": 2, "creator": "m", "artist": "a", "title": "t"}],
        }));
        assert_eq!(rows[0], json!({"md5": "ab", "artist": "a", "title": "t", "diff": "Hard", "mapper": "m", "stars": 5.4, "mode": "osu", "status": "ranked", "mapId": 9, "setId": 2}));
        assert_eq!((&rows[1]["md5"], &rows[1]["title"]), (&json!("cd"), &json!("")));
    }

    /// Talks to the real site: cargo test --release -- --ignored collector_live
    #[test]
    #[ignore]
    fn collector_live() {
        for (kind, search) in [("alltime", ""), ("week", ""), ("recent", ""), ("alltime", "stream & jump")] {
            let a = list(kind, search, None).unwrap();
            assert!(a["collections"].as_array().is_some_and(|c| !c.is_empty()), "{kind} {search}");
            if let Some(next) = a["next"].as_i64() {
                let b = list(kind, search, Some(next)).unwrap();
                assert_ne!(a["collections"][0]["id"], b["collections"][0]["id"], "{kind} {search}: second page");
            }
        }
        let one = list("alltime", &page_url(44), None).unwrap();
        assert_eq!(one["collections"][0]["name"], "speed practice");
        let (h, m) = (hashes(44).unwrap(), maps(44).unwrap());
        assert_eq!(h.len() as i64, one["collections"][0]["maps"].as_i64().unwrap());
        assert_eq!(h.len(), m.as_array().unwrap().len());
        assert!(h.iter().all(|h| h.len() == 32));
        assert!(hashes(99_999_999).unwrap_err().contains("isn't on osu!Collector"));
    }
}
