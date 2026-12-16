//! Test sessions: a repo on disk, the store with the session bindings, and transcript files with the lines that
//! Claude Code writes.

use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};
use store::Db;

pub struct Sim {
    pub dir: PathBuf,
    pub home: PathBuf,
    /// The main checkout, with the remote `me/app` and the branch `main`.
    pub app: PathBuf,
    pub binds: Db,
    edits: std::cell::Cell<usize>,
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stamp(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl Sim {
    pub fn new(name: &str) -> Sim {
        let dir = PathBuf::from("/tmp").canonicalize().unwrap().join(format!("pond-sim-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Sim::over(dir)
    }

    /// The sessions of a fixture that has its own files in `dir`.
    pub fn over(dir: PathBuf) -> Sim {
        let home = dir.join("home");
        let app = home.join("work/app");
        std::fs::create_dir_all(app.join(".git")).unwrap();
        std::fs::write(app.join(".git/config"), "[remote \"origin\"]\n\turl = git@github.com:me/app.git\n").unwrap();
        std::fs::write(app.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let binds = Db::memory(crate::memstore::SCHEMA).unwrap();
        binds.write().execute_batch(index::decided::SCHEMA).unwrap();
        Sim { dir, home, app, binds, edits: Default::default() }
    }

    pub fn repo(&self) -> String {
        crate::bus::repo_of(&self.app.to_string_lossy(), &self.home).unwrap()
    }

    /// A second worktree of the repo, as git makes it, on `branch`.
    pub fn worktree(&self, name: &str, branch: &str) -> PathBuf {
        let at = self.home.join("work").join(name);
        let gitdir = self.app.join(".git/worktrees").join(name);
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        std::fs::write(gitdir.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        at
    }

    pub fn transcript(&self, session: &str) -> PathBuf {
        self.dir.join(format!("{session}.jsonl"))
    }

    /// A hook event of the session in `cwd`: it binds the session, as the hooks do.
    pub fn bind_in(&self, session: &str, cwd: &std::path::Path, at: i64) {
        let file = self.transcript(session);
        crate::memstore::bind_at(&self.binds, session, Some(&cwd.to_string_lossy()), Some(&file.to_string_lossy()), None, at).unwrap();
    }

    pub fn bind(&self, session: &str, at: i64) {
        self.bind_in(session, &self.app, at);
    }

    fn line(&self, session: &str, v: Value) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.transcript(session)).unwrap();
        writeln!(f, "{v}").unwrap();
    }

    fn cwd_of(&self, session: &str) -> String {
        self.binds.read(|c| c.query_row("SELECT cwd FROM session_bind WHERE session_id = ?", [session], |r| r.get::<_, Option<String>>(0)))
            .ok().flatten().unwrap_or_else(|| self.app.to_string_lossy().into_owned())
    }

    /// A prompt of the user, with the hook event that comes with it.
    pub fn prompt(&self, session: &str, text: &str, at: i64) {
        if self.binds.read(|c| c.query_row("SELECT 1 FROM session_bind WHERE session_id = ?", [session], |r| r.get::<_, i64>(0))).is_err() {
            self.bind(session, at);
        } else {
            let cwd = self.cwd_of(session);
            self.bind_in(session, std::path::Path::new(&cwd), at);
        }
        self.line(session, json!({"type": "user", "isSidechain": false, "timestamp": stamp(at), "cwd": self.cwd_of(session),
                                  "message": {"role": "user", "content": text}}));
    }

    /// A call of an edit tool on `file` (a path in the folder of the session), with its result.
    pub fn edit_as(&self, session: &str, tool: &str, file: &str, failed: bool, at: i64) {
        let cwd = self.cwd_of(session);
        let id = format!("toolu_{}", self.edits.replace(self.edits.get() + 1));
        let key = if tool == "NotebookEdit" { "notebook_path" } else { "file_path" };
        self.line(session, json!({"type": "assistant", "isSidechain": false, "timestamp": stamp(at), "cwd": cwd,
            "message": {"role": "assistant", "stop_reason": "tool_use",
                        "content": [{"type": "tool_use", "id": id, "name": tool, "input": {key: format!("{cwd}/{file}"), "content": "x = 1\n"}}]}}));
        let mut result = json!({"type": "tool_result", "tool_use_id": id, "content": "ok"});
        if failed {
            result["is_error"] = json!(true);
        }
        self.line(session, json!({"type": "user", "isSidechain": false, "timestamp": stamp(at), "cwd": cwd,
                                  "message": {"role": "user", "content": [result]}, "toolUseResult": {"filePath": file}}));
    }

    pub fn edit(&self, session: &str, file: &str, at: i64) {
        self.edit_as(session, "Edit", file, false, at);
    }

    /// A text of the agent. `end`: it is the last text of the turn.
    pub fn say(&self, session: &str, text: &str, end: bool, at: i64) {
        self.line(session, json!({"type": "assistant", "isSidechain": false, "timestamp": stamp(at), "cwd": self.cwd_of(session),
            "message": {"role": "assistant", "stop_reason": if end { "end_turn" } else { "tool_use" }, "content": [{"type": "text", "text": text}]}}));
    }

    /// A line that is no message: most bytes of a real transcript.
    pub fn filler(&self, session: &str, bytes: usize) {
        self.line(session, json!({"parentUuid": null, "isSidechain": false, "attachment": {"type": "hook_success", "stdout": "x".repeat(bytes)},
                                  "type": "attachment"}));
    }
}
