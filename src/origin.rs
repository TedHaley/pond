//! Where an agent session ran: the terminal app, its pane and the entry point of the agent. pond reads this from
//! three places. The hooks and the MCP bridge are child processes of the agent, so each sends the environment of
//! the terminal of the agent. The transcript of a session gives the entry point when the agent writes it there.
//! `pond open` uses the record to continue a thought in the app where its session ran.

use std::io::{BufRead, Read};
use std::path::Path;

use index::Index;
use serde_json::{Map, Value, json};
use store::Db;
use store::rusqlite::{OptionalExtension, params};

/// One row for each session. A connection with no known session has the key `conn:<id>`.
pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS session_origin (
  key TEXT PRIMARY KEY, client TEXT, cwd TEXT, first_at INTEGER, last_at INTEGER,
  origin TEXT NOT NULL CHECK (json_valid(origin))
) STRICT;
CREATE INDEX IF NOT EXISTS session_origin_cwd ON session_origin(cwd, last_at);
";

/// The variables that say where a terminal runs, and the key of each in the record.
const VARS: [(&str, &str); 12] = [
    ("TERM_PROGRAM", "term"),
    ("TMUX", "tmux"),
    ("TMUX_PANE", "tmux_pane"),
    ("REX_SESSION", "rex_session"),
    ("REX_BLOCK", "rex_block"),
    ("REX_BIN_DIR", "rex_bin_dir"),
    ("ORCA_CLI_BIN_DIR", "orca_bin_dir"),
    ("ITERM_SESSION_ID", "iterm_session"),
    ("TERM_SESSION_ID", "terminal_session"),
    ("__CFBundleIdentifier", "bundle"),
    ("CLAUDE_CODE_ENTRYPOINT", "entrypoint"),
    ("VSCODE_PID", "vscode_pid"),
];
const VALUE_MAX: usize = 300;
/// A transcript gives its entry point in its first lines. pond reads no more than this.
const TRANSCRIPT_MAX: u64 = 512 * 1024;
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "fish", "dash", "env", "login"];

/// The record from a set of variables. `agent`: the process id and the program name of the agent.
pub fn capture(var: impl Fn(&str) -> Option<String>, agent: Option<(u32, String)>) -> Value {
    let mut o = Map::new();
    for (name, key) in VARS {
        if let Some(v) = var(name).filter(|v| !v.is_empty()) {
            o.insert(key.to_string(), json!(v.chars().take(VALUE_MAX).collect::<String>()));
        }
    }
    if let Some((pid, exe)) = agent {
        o.insert("agent_pid".into(), json!(pid));
        o.insert("agent_exe".into(), json!(exe));
    }
    Value::Object(o)
}

/// The record of this process: a hook or an MCP bridge that an agent started.
pub fn here() -> Value {
    capture(|k| std::env::var(k).ok(), agent_process())
}

/// The nearest parent process that is not a shell. An agent can start its hook through a shell.
fn agent_process() -> Option<(u32, String)> {
    crate::agentpid::ancestors(crate::agentpid::DEPTH + 1).into_iter().find_map(|pid| {
        let exe = exe_name(pid)?;
        (!SHELLS.contains(&exe.as_str())).then_some((pid, exe))
    })
}

#[cfg(target_os = "macos")]
fn exe_name(pid: u32) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: proc_pidpath writes at most the given size into the buffer
    let n = unsafe { libc::proc_pidpath(pid as libc::c_int, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    let path = String::from_utf8_lossy(&buf[..n as usize]).to_string();
    Some(path.rsplit('/').next().unwrap_or(&path).to_string())
}

#[cfg(not(target_os = "macos"))]
fn exe_name(_pid: u32) -> Option<String> {
    None
}

/// True when process `pid` runs and started before `at` (seconds since 1970). The start time guards against a
/// process id that the system gave to a new process.
#[cfg(target_os = "macos")]
fn alive(pid: u32, at: i64) -> bool {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: proc_pidinfo writes at most `size` bytes into the struct it is given
    let n = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    n == size && (info.pbi_start_tvsec as i64) <= at
}

#[cfg(not(target_os = "macos"))]
fn alive(_pid: u32, _at: i64) -> bool {
    false
}

/// A record from the network: only the known keys, with short text values.
pub fn clean(v: &Value) -> Value {
    let mut o = Map::new();
    for (_, key) in VARS {
        if let Some(s) = v[key].as_str().filter(|s| !s.is_empty()) {
            o.insert(key.to_string(), json!(s.chars().take(VALUE_MAX).collect::<String>()));
        }
    }
    if let Some(pid) = v["agent_pid"].as_u64().filter(|p| *p > 1 && *p <= u32::MAX as u64) {
        o.insert("agent_pid".into(), json!(pid));
    }
    if let Some(exe) = v["agent_exe"].as_str().filter(|s| !s.is_empty()) {
        o.insert("agent_exe".into(), json!(exe.chars().take(VALUE_MAX).collect::<String>()));
    }
    Value::Object(o)
}

/// Save the record of a session. `key`: the session id without its `claude:` prefix, or `conn:<id>`. `via`: `hook`
/// or `mcp`. An empty record changes nothing.
pub fn save(db: &Db, key: &str, via: &str, client: &str, cwd: &str, origin: &Value, at: i64) {
    let mut o = match clean(origin) {
        Value::Object(o) if !o.is_empty() => o,
        _ => return,
    };
    if key.is_empty() {
        return;
    }
    o.insert("via".into(), json!(via));
    let _ = db.tx(|t| {
        t.execute("INSERT INTO session_origin (key, client, cwd, first_at, last_at, origin) VALUES (?1, ?2, ?3, ?4, ?4, ?5) \
                   ON CONFLICT(key) DO UPDATE SET client = COALESCE(NULLIF(excluded.client, ''), client), \
                   cwd = COALESCE(NULLIF(excluded.cwd, ''), cwd), last_at = excluded.last_at, origin = excluded.origin",
                  params![key, client, cwd, at, Value::Object(o).to_string()])?;
        Ok(())
    });
}

fn row(db: &Db, sql: &str, args: &[&str]) -> Option<(Value, i64)> {
    let (text, at): (String, i64) = db.read(|c| c.query_row(sql, store::rusqlite::params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?))).optional())
        .ok().flatten()?;
    Some((serde_json::from_str(&text).ok()?, at))
}

/// The entry point that a transcript names, for example `cli`. Claude Code writes it on its lines.
fn entrypoint(path: &Path) -> Option<String> {
    const KEY: &str = "\"entrypoint\":\"";
    let file = std::fs::File::open(path).ok()?;
    for line in std::io::BufReader::new(file.take(TRANSCRIPT_MAX)).lines().map_while(Result::ok) {
        if let Some(at) = line.find(KEY) {
            let rest = &line[at + KEY.len()..];
            let value = &rest[..rest.find('"')?];
            return (!value.is_empty() && value.len() <= 60).then(|| value.to_string());
        }
    }
    None
}

/// Where session `sid` ran (an id with its source, such as `claude:<uuid>`). The agent and the folder come from the
/// index. The terminal comes from the record of the session. A session of another agent has no record of its own
/// when the bridge did not know the session: then the newest record of that agent in the same folder stands in,
/// and `match` is `folder`. `open` says that the agent process of the session still runs.
pub fn of(ix: &Index, db: Option<&Db>, sid: &str) -> Option<Value> {
    let (source, _) = sid.split_once(':')?;
    let (folder, path): (String, String) = ix.db.read(|c| c.query_row(
        "SELECT COALESCE(project, ''), COALESCE(path, '') FROM sessions WHERE id = ?", [sid], |r| Ok((r.get(0)?, r.get(1)?)))).ok()?;
    let mut o = Map::new();
    o.insert("agent".into(), json!(source));
    o.insert("folder".into(), json!(folder));
    let raw = crate::memstore::raw_session(sid);
    let exact = db.and_then(|db| row(db, "SELECT origin, last_at FROM session_origin WHERE key = ?", &[&raw]));
    let near = || db.filter(|_| source != "claude" && !folder.is_empty()).and_then(|db| row(db,
        "SELECT origin, last_at FROM session_origin WHERE key LIKE 'conn:%' AND cwd = ? AND lower(client) LIKE ? ORDER BY last_at DESC LIMIT 1",
        &[&folder, &format!("%{source}%")]));
    let found = exact.map(|f| (f, "session")).or_else(|| near().map(|f| (f, "folder")));
    if let Some(((record, at), how)) = found {
        let open = how == "session" && record["agent_pid"].as_u64().is_some_and(|pid| alive(pid as u32, at));
        for (k, v) in record.as_object().into_iter().flatten() {
            o.insert(k.clone(), v.clone());
        }
        o.insert("match".into(), json!(how));
        o.insert("at".into(), json!(at));
        o.insert("open".into(), json!(open));
    }
    if !o.contains_key("entrypoint") {
        if let Some(e) = entrypoint(Path::new(&path)) {
            o.insert("entrypoint".into(), json!(e));
        }
    }
    Some(Value::Object(o))
}

/// Add `origin` to each thought card: where the session ran that `resume` continues.
pub fn add_to_cards(ix: &Index, db: Option<&Db>, cards: &mut Value) {
    for card in cards["thoughts"].as_array_mut().into_iter().flatten() {
        if let Some(o) = card["resume_session"].as_str().and_then(|sid| of(ix, db, sid)) {
            card["origin"] = o;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_keeps_the_known_variables_and_the_agent() {
        let var = |k: &str| match k {
            "TERM_PROGRAM" => Some("rex".to_string()),
            "REX_BLOCK" => Some("block:1".to_string()),
            "TMUX" => Some(String::new()),
            "HOME" => Some("/Users/me".to_string()),
            _ => None,
        };
        let o = capture(var, Some((42, "claude".into())));
        assert_eq!(o, json!({"term": "rex", "rex_block": "block:1", "agent_pid": 42, "agent_exe": "claude"}));
    }

    #[test]
    fn clean_drops_unknown_keys_and_cuts_long_values() {
        let long = "x".repeat(VALUE_MAX + 50);
        let o = clean(&json!({"term": long, "secret": "s", "agent_pid": 1, "entrypoint": "cli"}));
        assert_eq!(o["term"].as_str().unwrap().len(), VALUE_MAX);
        assert_eq!(o["entrypoint"], "cli");
        assert!(o.get("secret").is_none());
        assert!(o.get("agent_pid").is_none());
    }

    #[test]
    fn save_then_read_keeps_the_newest_record() {
        let db = Db::open(Path::new(""), "", 0).unwrap();
        db.write().execute_batch(SCHEMA).unwrap();
        save(&db, "abc", "hook", "", "/w", &json!({"term": "rex"}), 10);
        save(&db, "abc", "mcp", "claude-code", "", &json!({"term": "iTerm.app"}), 20);
        save(&db, "abc", "mcp", "", "", &json!({}), 30);
        let (o, at) = row(&db, "SELECT origin, last_at FROM session_origin WHERE key = ?", &["abc"]).unwrap();
        assert_eq!((o["term"].as_str(), o["via"].as_str(), at), (Some("iTerm.app"), Some("mcp"), 20));
        let (cwd, client): (String, String) = db.read(|c| c.query_row("SELECT cwd, client FROM session_origin", [], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap();
        assert_eq!((cwd.as_str(), client.as_str()), ("/w", "claude-code"));
    }

    #[test]
    fn entrypoint_comes_from_the_first_line_that_names_it() {
        let dir = std::env::temp_dir().join(format!("pond-origin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.jsonl");
        std::fs::write(&file, "{\"type\":\"summary\"}\n{\"type\":\"user\",\"entrypoint\":\"cli\",\"cwd\":\"/w\"}\n").unwrap();
        assert_eq!(entrypoint(&file).as_deref(), Some("cli"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
