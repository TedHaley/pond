//! What a Claude Code session does, read from its transcript file: the prompt that it works on, the files that its
//! edit tools changed, and the last text of each turn that changed files. The transcript is the only source, so
//! pond stores none of this.
//!
//! A transcript grows fast: each API request adds its attachments, about 50 KB. So the file is not read as a fixed
//! tail. The first read takes the last FIRST_BYTES. Each later read takes only the bytes that came after the last
//! one, at most STEP_BYTES of them. A file with the same size and time as at the last read costs one `stat` call.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use serde::Deserialize;
use serde::de::{Deserializer, SeqAccess, Visitor};

pub const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
const FIRST_BYTES: u64 = 1024 * 1024;
const STEP_BYTES: u64 = 1024 * 1024;
/// The first prompt is near the start of the file, after the attachments of the session start.
const HEAD_BYTES: u64 = 256 * 1024;
const EDITS: usize = 200;
const RESULTS: usize = 20;
const PROMPT_CHARS: usize = 400;
/// A session of one user has few transcripts that are live at one time.
const CACHE_FILES: usize = 64;

/// A file that an edit tool of the session changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    /// The path as the tool got it.
    pub path: String,
    /// The channel of the checkout that holds the file. None: the file is in no repo.
    pub repo: Option<String>,
    /// The path from the root of the checkout, so that two worktrees of one repo give the same value. The full
    /// path for a file in no repo.
    pub file: String,
    pub at: i64,
    id: String,
}

/// The last text of the agent in a turn that changed files.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnResult {
    pub at: i64,
    /// One line, at most `super::TEXT_CHARS` characters, with no path of the session folder.
    pub text: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activity {
    /// The first prompt of the user that passes the skip rules of the prompt hook.
    pub work: Option<String>,
    /// The last such prompt.
    pub last: Option<String>,
    /// The newest change of each file, oldest first.
    pub edits: Vec<Edit>,
    pub results: Vec<TurnResult>,
}

struct Content(Vec<Block>);

#[derive(Deserialize, Default)]
struct Block {
    #[serde(rename = "type", default)]
    kind: String,
    text: Option<String>,
    name: Option<String>,
    id: Option<String>,
    input: Option<Input>,
    tool_use_id: Option<String>,
    is_error: Option<bool>,
}

#[derive(Deserialize)]
struct Input {
    file_path: Option<String>,
    notebook_path: Option<String>,
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Content, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Content;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a text or a list of blocks")
            }
            fn visit_str<E>(self, s: &str) -> Result<Content, E> {
                Ok(Content(vec![Block { kind: "text".into(), text: Some(s.to_string()), ..Default::default() }]))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Content, A::Error> {
                let mut blocks = Vec::new();
                while let Some(b) = seq.next_element::<Block>()? {
                    blocks.push(b);
                }
                Ok(Content(blocks))
            }
            fn visit_unit<E>(self) -> Result<Content, E> {
                Ok(Content(Vec::new()))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Deserialize)]
struct Message {
    content: Option<Content>,
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "isSidechain", default)]
    side: bool,
    #[serde(rename = "isMeta", default)]
    meta: bool,
    timestamp: Option<String>,
    cwd: Option<String>,
    message: Option<Message>,
}

/// The place of a changed file: the channel of its checkout and its path from the root of that checkout.
pub fn place(path: &str, cwd: &str) -> (Option<String>, String) {
    let given = Path::new(path.trim());
    let full = if given.is_absolute() { given.to_path_buf() } else { Path::new(cwd).join(given) };
    let root = full.ancestors().skip(1).find(|d| d.join(".git").exists());
    let inside = root.and_then(|r| Some((index::family::key(r)?, full.strip_prefix(r).ok()?.to_string_lossy().into_owned())));
    match inside {
        Some((repo, file)) if !file.is_empty() => (Some(repo), file),
        _ => (None, full.to_string_lossy().into_owned()),
    }
}

fn seconds(timestamp: Option<&str>) -> i64 {
    timestamp.and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map_or(0, |d| d.timestamp())
}

fn passes(prompt: &str) -> bool {
    crate::hook::skip_reason(&serde_json::json!({"prompt": prompt, "cwd": "/"})).is_none()
}

/// The turn that is open at the end of the bytes read so far.
#[derive(Default)]
struct Turn {
    files: Vec<(String, String)>,
    text: Option<(String, i64)>,
}

#[derive(Default)]
struct Parser {
    out: Activity,
    turn: Turn,
}

impl Parser {
    fn result(&mut self, text: &str, at: i64, cwd: &str) {
        if self.turn.files.is_empty() {
            return;
        }
        let folder = format!("{}/", cwd.trim_end_matches('/'));
        let text = if cwd.is_empty() { text.to_string() } else { text.replace(&folder, "") };
        let files = std::mem::take(&mut self.turn.files).into_iter().map(|(_, path)| path).collect();
        self.out.results.push(TurnResult { at, text: super::cut(&super::one_line(&text), super::TEXT_CHARS), files });
        if self.out.results.len() > RESULTS {
            self.out.results.remove(0);
        }
    }

    fn line(&mut self, raw: &str) {
        // Most bytes of a transcript are attachments and copies of API requests. This test leaves them unparsed.
        if !raw.contains("\"type\":\"user\"") && !raw.contains("\"type\":\"assistant\"") {
            return;
        }
        let Ok(l) = serde_json::from_str::<Line>(raw) else { return };
        if l.side || l.meta || (l.kind != "user" && l.kind != "assistant") {
            return;
        }
        let Some(Content(blocks)) = l.message.as_ref().and_then(|m| m.content.as_ref()) else { return };
        let at = seconds(l.timestamp.as_deref());
        let cwd = l.cwd.as_deref().unwrap_or("");
        let text: Vec<&str> = blocks.iter().filter(|b| b.kind == "text").filter_map(|b| b.text.as_deref()).filter(|t| !t.trim().is_empty()).collect();
        if l.kind == "user" {
            for b in blocks.iter().filter(|b| b.kind == "tool_result" && b.is_error == Some(true)) {
                // an edit that failed or that a hook refused changed no file
                self.out.edits.retain(|e| Some(&e.id) != b.tool_use_id.as_ref());
                self.turn.files.retain(|(id, _)| Some(id) != b.tool_use_id.as_ref());
            }
            if text.is_empty() || blocks.iter().any(|b| b.kind == "tool_result") {
                return;
            }
            // A prompt of the user starts a turn. A turn with no end mark ends here.
            if let Some((last, last_at)) = self.turn.text.take() {
                self.result(&last, last_at, cwd);
            }
            self.turn = Turn::default();
            let prompt = text.join(" ");
            if passes(&prompt) {
                let prompt = super::cut(&super::one_line(&prompt), PROMPT_CHARS);
                if self.out.work.is_none() {
                    self.out.work = Some(prompt.clone());
                }
                self.out.last = Some(prompt);
            }
            return;
        }
        for b in blocks.iter().filter(|b| b.kind == "tool_use" && b.name.as_deref().is_some_and(|n| EDIT_TOOLS.contains(&n))) {
            let Some(path) = b.input.as_ref().and_then(|i| i.file_path.clone().or_else(|| i.notebook_path.clone())) else { continue };
            let id = b.id.clone().unwrap_or_default();
            let (repo, file) = place(&path, cwd);
            self.out.edits.retain(|e| e.path != path);
            if !self.turn.files.iter().any(|(_, p)| *p == path) {
                self.turn.files.push((id.clone(), path.clone()));
            }
            self.out.edits.push(Edit { path, repo, file, at, id });
            if self.out.edits.len() > EDITS {
                self.out.edits.remove(0);
            }
        }
        if !text.is_empty() {
            let last = text.join(" ");
            if l.message.as_ref().and_then(|m| m.stop_reason.as_deref()) == Some("end_turn") {
                self.result(&last, at, cwd);
                self.turn.text = None;
            } else {
                self.turn.text = Some((last, at));
            }
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        for raw in String::from_utf8_lossy(bytes).lines() {
            self.line(raw);
        }
    }
}

struct Entry {
    size: u64,
    time: SystemTime,
    /// The end of the last whole line that was read.
    offset: u64,
    parser: Parser,
    shared: Arc<Activity>,
}

static CACHE: LazyLock<Mutex<HashMap<PathBuf, Entry>>> = LazyLock::new(Mutex::default);

fn read_range(path: &Path, from: u64, len: u64) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(path).ok()?;
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::with_capacity(len as usize);
    f.take(len).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// The first prompt of the file that passes the skip rules, from its first HEAD_BYTES.
fn first_prompt(path: &Path) -> Option<String> {
    let mut p = Parser::default();
    let head = read_range(path, 0, HEAD_BYTES)?;
    let whole = head.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    p.feed(&head[..whole]);
    p.out.work
}

/// Read `path` from the offset of `e` to its end, or its last STEP_BYTES when it has more. `inside`: the offset
/// can be inside a line. After a jump it is, and the turn that was open is unknown.
fn advance(path: &Path, e: &mut Entry, size: u64, inside: bool) {
    let mut from = e.offset;
    let jump = size - from > STEP_BYTES.max(FIRST_BYTES);
    if jump {
        from = size - STEP_BYTES;
        e.parser.turn = Turn::default();
    }
    let Some(buf) = read_range(path, from, size - from) else { return };
    let start = if jump || inside { buf.iter().position(|b| *b == b'\n').map_or(buf.len(), |i| i + 1) } else { 0 };
    // a last line with no newline is not complete yet: the next read takes it
    let end = buf.iter().rposition(|b| *b == b'\n').map_or(start, |i| i + 1).max(start);
    e.parser.feed(&buf[start..end]);
    e.offset = from + end as u64;
}

/// What the session of this transcript does. None: the file cannot be read.
pub fn activity(path: &Path) -> Option<Arc<Activity>> {
    let meta = std::fs::metadata(path).ok()?;
    let (size, time) = (meta.len(), meta.modified().ok()?);
    let mut cache = CACHE.lock().ok()?;
    if let Some(e) = cache.get(path) && e.size == size && e.time == time {
        return Some(e.shared.clone());
    }
    let mut e = match cache.remove(path) {
        // a file that got shorter is a new file
        Some(e) if e.offset <= size => e,
        _ => {
            let mut parser = Parser::default();
            if size > FIRST_BYTES {
                parser.out.work = first_prompt(path);
            }
            Entry { size: 0, time, offset: size.saturating_sub(FIRST_BYTES), parser, shared: Arc::default() }
        }
    };
    let inside = e.size == 0 && e.offset > 0;
    advance(path, &mut e, size, inside);
    (e.size, e.time) = (size, time);
    e.shared = Arc::new(e.parser.out.clone());
    let shared = e.shared.clone();
    if cache.len() >= CACHE_FILES && let Some(old) = cache.iter().min_by_key(|(_, e)| e.time).map(|(p, _)| p.clone()) {
        cache.remove(&old);
    }
    cache.insert(path.to_path_buf(), e);
    Some(shared)
}

#[cfg(test)]
mod tests;
