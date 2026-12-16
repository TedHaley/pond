//! `pond hook pre-edit`, which runs on PreToolUse of the file edit tools. The daemon answers with a warning when
//! another active session changed the same file a short time ago, and with the messages, the turn results and the
//! list of other sessions that the session did not get yet (`bus::presence`). The answer has no permission
//! decision, so it never blocks the edit.
//!
//! The event also binds the session to its folder and its transcript, so that the other sessions see a session
//! whose prompts were all too short for the prompt hook.
//!
//! The client has the same rules as the prompt client: a hard deadline, always exit 0, and only a valid answer on
//! stdout.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{CLIENT_DEADLINE_MS, CONNECT_MS, HookMode, OUT_MAX, budget_of, port_of, read_stdin, since_spawn};
use crate::bus::presence::{self, Here};

pub const EVENTS: [&str; 1] = ["pre-edit"];
/// The input of an edit event holds the new text of the file.
const STDIN_MAX: u64 = 4 << 20;
/// A larger input is not parsed as JSON: its fields are read from the text, which costs less time.
const PARSE_MAX: usize = 256 * 1024;

/// The first text value of `"key": "…"` in JSON text that can be cut off. The hook input has its own fields before
/// the tool input, so the first one is the field of the hook and not text inside the content of a file.
fn scan(raw: &str, key: &str) -> Option<String> {
    let name = format!("\"{key}\"");
    let mut from = 0;
    while let Some(at) = raw[from..].find(&name).map(|i| from + i) {
        from = at + name.len();
        let rest = raw[from..].trim_start();
        let (Some(value), false) = (rest.strip_prefix(':').map(str::trim_start), raw[..at].ends_with('\\')) else { continue };
        if !value.starts_with('"') {
            continue;
        }
        let mut escaped = false;
        let end = value.char_indices().skip(1).find(|(_, c)| {
            let closes = *c == '"' && !escaped;
            escaped = *c == '\\' && !escaped;
            closes
        })?.0;
        return serde_json::from_str(&value[..=end]).ok();
    }
    None
}

/// The fields of the hook input that the daemon needs, without the content of the file.
fn fields(input: &[u8]) -> Result<Value, String> {
    if input.len() <= PARSE_MAX {
        let v: Value = serde_json::from_slice(input).map_err(|e| format!("stdin: {e}"))?;
        let tool = &v["tool_input"];
        return Ok(json!({
            "session_id": v["session_id"], "cwd": v["cwd"], "transcript_path": v["transcript_path"], "agent_id": v["agent_id"],
            "tool_name": v["tool_name"], "file": tool["file_path"].as_str().or(tool["notebook_path"].as_str()),
        }));
    }
    let raw = String::from_utf8_lossy(input);
    let get = |k: &str| scan(&raw, k);
    Ok(json!({
        "session_id": get("session_id"), "cwd": get("cwd"), "transcript_path": get("transcript_path"), "agent_id": get("agent_id"),
        "tool_name": get("tool_name"), "file": get("file_path").or_else(|| get("notebook_path")),
    }))
}

/// The answer of `pond hook <event>` to print, or why there is none.
pub fn client(event: &str, args: &[String], start: Instant) -> Result<String, String> {
    if store::env_str("HOOK").is_some_and(|v| v == "0") {
        return Err("POND_HOOK=0".into());
    }
    let port = port_of(args);
    let mut body = fields(&read_stdin(STDIN_MAX)?)?;
    if body["session_id"].as_str().is_none_or(str::is_empty) || body["cwd"].as_str().is_none_or(str::is_empty) {
        return Err("skip: no session or no cwd".into());
    }
    if body["file"].as_str().is_none_or(str::is_empty) {
        return Err("skip: no file".into());
    }
    let total = Duration::from_millis(CLIENT_DEADLINE_MS).saturating_sub(since_spawn(start));
    body["deadline_ms"] = json!(total.as_millis() as u64);
    body["pids"] = json!(crate::agentpid::ancestors(crate::agentpid::DEPTH));
    body["origin"] = crate::origin::here();
    let r = crate::http::local_deadline(port, "POST", &format!("/hook/{event}"), Some(&body.to_string()), Duration::from_millis(CONNECT_MS), total)?;
    if r.status != 200 {
        return Err(format!("status {}", r.status));
    }
    if r.body.len() >= OUT_MAX {
        return Err("answer too large".into());
    }
    let a: Value = serde_json::from_str(&r.body).map_err(|e| format!("answer: {e}"))?;
    let out = &a["hookSpecificOutput"];
    match out["additionalContext"].as_str() {
        Some(t) if !t.trim().is_empty() && out["hookEventName"] == "PreToolUse" && out.get("permissionDecision").is_none() => Ok(r.body),
        _ => Err("no additionalContext".into()),
    }
}

/// What the route needs from the daemon. It needs no index and no model, so it also answers while the index opens.
pub struct Env<'a> {
    pub bus: &'a store::Db,
    /// The store with the session bindings.
    pub binds: Option<&'a store::Db>,
    pub home: &'a Path,
    pub mode: HookMode,
}

/// One event up to its answer. `now`: seconds since 1970.
pub fn handle(event: &str, body: &[u8], env: &Env, t0: Instant, now: i64) -> Option<Value> {
    let v: Value = serde_json::from_slice(body).ok()?;
    if env.mode == HookMode::Off || event != "pre-edit" {
        return None;
    }
    let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty());
    let session = crate::memstore::raw_session(text("session_id")?);
    let cwd = text("cwd")?;
    let pids: Vec<u32> = v["pids"].as_array().into_iter().flatten().filter_map(|p| p.as_u64().map(|p| p as u32)).collect();
    if !pids.is_empty() {
        crate::agentpid::agents().saw(&session, &pids, now as f64);
    }
    let offer = text("file").and_then(crate::suggest::offer);
    let edit_answer = |text: &str| json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "additionalContext": text}});
    // A folder that pond offers is not indexed, so it is often in no repo: the offer goes out alone.
    let Some(repo) = crate::bus::repo_of(cwd, env.home) else {
        return offer.map(|o| edit_answer(&o)).filter(|a| t0.elapsed() <= budget_of(&v) && a.to_string().len() < OUT_MAX);
    };
    if let Some(binds) = env.binds {
        let _ = crate::memstore::bind_at(binds, &session, Some(cwd), text("transcript_path"), None, now);
        crate::origin::save(binds, &session, "hook", "", cwd, &v["origin"], now);
    }
    let reader = crate::bus::Reader::of_session(env.binds, &session);
    let main = v.get("agent_id").is_none_or(Value::is_null);
    let place = text("file").and_then(|f| presence::place(f, cwd));
    let d = presence::for_edit(env.bus, env.binds, &reader, &Here { repo: &repo, cwd }, place.as_ref(), main, now);
    let text: Vec<String> = [d.as_ref().map(|d| d.text.clone()), offer].into_iter().flatten().collect();
    if text.is_empty() {
        return None;
    }
    let answer = edit_answer(&text.join("\n\n"));
    // As in the prompt route: nothing is stored for an answer that the client does not wait for or that Claude
    // Code does not take.
    let fits = t0.elapsed() <= budget_of(&v) && answer.to_string().len() < OUT_MAX;
    (fits && d.as_ref().is_none_or(|d| d.commit(env.bus, now))).then_some(answer)
}

/// `POST /hook/<event>` in the daemon.
pub fn serve(event: &str, body: &[u8]) -> (u16, Option<Value>) {
    let t0 = Instant::now();
    let Some(bus) = crate::bus::db() else { return (204, None) };
    let home = store::home();
    let env = Env { bus, binds: crate::memstore::db(), home: &home, mode: super::mode() };
    match handle(event, body, &env, t0, store::now() as i64) {
        Some(answer) => (200, Some(answer)),
        None => (204, None),
    }
}

#[cfg(test)]
mod tests;
