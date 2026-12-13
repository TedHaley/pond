//! Artifacts for agents and for the user: the MCP tools, the page route of the daemon (`GET /a/<id>`) and the
//! commands `pond artifacts` and `pond publish`. The store is `index::artifacts`. All of it stays on this Mac.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};

use serde_json::{Map, Value, json};

use index::artifacts::{self, Meta, Publish};

/// The port of the daemon, for the URL of an artifact. The daemon sets it at start.
static PORT: AtomicU16 = AtomicU16::new(8790);

pub fn set_port(port: u16) {
    PORT.store(port, Ordering::Relaxed);
}

pub fn url(port: u16, id: &str) -> String {
    format!("http://127.0.0.1:{port}/a/{id}")
}

fn daemon_url(id: &str) -> String {
    url(PORT.load(Ordering::Relaxed), id)
}

fn text<'a>(a: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

/// A version number argument. Agents also send it as text.
fn version(a: &Map<String, Value>, k: &str) -> Result<Option<u32>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
            .map(Some).ok_or_else(|| format!("{k} is a version number from 1")),
    }
}

fn row(m: &Meta, url: String) -> Value {
    json!({"id": m.id, "title": m.title, "version": m.version, "updated_at": m.updated_at, "url": url})
}

/// The `publish_artifact` tool. The artifact keeps the session of the caller when pond can tell it, and the
/// working folder of the connection.
pub fn mcp_publish(e: &crate::engine::Engine, a: &Map<String, Value>, conn: &crate::mcp::Conn) -> Result<Value, String> {
    let title = text(a, "title");
    let session = crate::memstore::db()
        .and_then(|db| crate::memstore::tool_caller(db, &e.ix, text(a, "session"), &conn.id, &conn.cwd, title.unwrap_or("")))
        .map(|found| found.0);
    crate::usage::note_session(session.clone());
    // the id of the index, so that a reader of the export can join an artifact to its session lines
    let session = session.map(|s| format!("claude:{s}"));
    let m = artifacts::publish(&store::data_dir(), &Publish {
        title,
        html: a.get("html").and_then(Value::as_str).unwrap_or(""),
        id: text(a, "id"),
        base_version: version(a, "base_version")?,
        session: session.as_deref(),
        folder: &conn.cwd,
    })?;
    Ok(json!({"id": m.id, "version": m.version, "url": daemon_url(&m.id)}))
}

/// The `artifacts` tool.
pub fn mcp_list(a: &Map<String, Value>) -> Result<Value, String> {
    let rows: Vec<Value> = artifacts::list(&store::data_dir(), text(a, "query")).iter().map(|m| row(m, daemon_url(&m.id))).collect();
    Ok(json!({"artifacts": rows}))
}

/// The `read_artifact` tool.
pub fn mcp_read(a: &Map<String, Value>) -> Result<Value, String> {
    let id = text(a, "id").ok_or("give the id of the artifact")?;
    let want = version(a, "version")?;
    match artifacts::read(&store::data_dir(), id, want)? {
        Some((m, v, html)) => Ok(json!({"meta": m, "version": v, "url": daemon_url(&m.id), "html": html})),
        None => Err(match (artifacts::meta(&store::data_dir(), id)?, want) {
            (Some(m), Some(v)) => format!("artifact {} has no version {v}; its live version is {}", m.id, m.version),
            _ => format!("no artifact has the id {id}"),
        }),
    }
}

/// The `delete_artifact` tool.
pub fn mcp_delete(a: &Map<String, Value>) -> Result<Value, String> {
    let id = text(a, "id").ok_or("give the id of the artifact")?;
    artifacts::delete(&store::data_dir(), id)?;
    Ok(Value::String(format!("Deleted artifact {id} and all its versions.")))
}

/// The page for `GET /a/<id>` and `GET /a/<id>?v=<n>`: `rest` is the path after `/a/`. None is a 404: the id is
/// not a UUID, or no such artifact or version exists.
pub fn page(rest: &str, query: &HashMap<String, String>) -> Option<String> {
    let want = match query.get("v") {
        Some(v) => Some(v.parse::<u32>().ok()?),
        None => None,
    };
    artifacts::read(&store::data_dir(), rest, want).ok().flatten().map(|found| found.2)
}

/// `pond artifacts [query]`.
pub fn cli_list(port: u16, query: &str) -> bool {
    let all = artifacts::list(&store::data_dir(), Some(query));
    if all.is_empty() {
        println!("{}", if query.trim().is_empty() { "No artifacts." } else { "No artifact has this text in its title." });
        return true;
    }
    for m in all {
        println!("{}  v{:<3} {}\n    {}", m.updated_at, m.version, m.title, url(port, &m.id));
    }
    true
}

/// The text of the `<title>` element of a page, when it has one.
fn html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower[open..].find('>')? + 1;
    let end = start + lower[start..].find("</title")?;
    let t = html[start..end].split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

/// `pond publish <file.html> [--title T] [--id ID]`. With no title, a new artifact gets the `<title>` of the page,
/// else the name of the file. With `--id`, the live version is the base, and the title stays when none is given.
pub fn cli_publish(port: u16, file: Option<&str>, title: Option<&str>, id: Option<&str>) -> bool {
    let Some(file) = file else {
        eprintln!("usage: pond publish <file.html> [--title T] [--id ID]");
        return false;
    };
    let run = || -> Result<Meta, String> {
        let html = std::fs::read_to_string(file).map_err(|e| format!("read {file}: {e}"))?;
        let data = store::data_dir();
        let base_version = match id {
            Some(id) => Some(artifacts::meta(&data, id)?.ok_or_else(|| format!("no artifact has the id {id}"))?.version),
            None => None,
        };
        let from_page = || html_title(&html).or_else(|| std::path::Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()));
        let title = title.map(String::from).or_else(|| if id.is_none() { from_page() } else { None });
        let folder = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        artifacts::publish(&data, &Publish { title: title.as_deref(), html: &html, id, base_version, session: None, folder: &folder })
    };
    match run() {
        Ok(m) => {
            println!("published \"{}\" (version {}, id {})\n{}", m.title, m.version, m.id, url(port, &m.id));
            true
        }
        Err(e) => {
            eprintln!("{e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn a_version_argument_is_a_number_from_1() {
        assert_eq!(version(&args(json!({})), "v"), Ok(None));
        assert_eq!(version(&args(json!({"v": null})), "v"), Ok(None));
        assert_eq!(version(&args(json!({"v": 3})), "v"), Ok(Some(3)));
        assert_eq!(version(&args(json!({"v": " 3 "})), "v"), Ok(Some(3)));
        for bad in [json!(0), json!(-1), json!("x"), json!(1.5), json!(u64::MAX)] {
            assert!(version(&args(json!({"v": bad})), "v").is_err());
        }
    }

    #[test]
    fn the_title_of_a_page_is_read() {
        assert_eq!(html_title("<html><head><TITLE lang=\"en\">\n  Road\n map </Title></head>").as_deref(), Some("Road map"));
        assert_eq!(html_title("<title></title>"), None);
        assert_eq!(html_title("<h1>no title</h1>"), None);
    }

    #[test]
    fn the_url_names_the_port_and_the_id() {
        assert_eq!(url(8791, "00000000-0000-4000-8000-000000000000"), "http://127.0.0.1:8791/a/00000000-0000-4000-8000-000000000000");
    }
}
