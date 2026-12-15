//! Which agent process a hook call and an MCP connection come from. Claude Code starts the prompt hook and the
//! MCP bridge as its own child processes, so a shared parent process id joins a connection to the session id that
//! only the hook knows. This works for a session that the index does not hold yet.

use std::collections::HashMap;
use std::sync::Mutex;

/// The hook and the bridge each send this many parents: the agent, or one wrapper (a shell) and the agent.
pub const DEPTH: usize = 2;
const KEPT: usize = 2000;

/// The process ids of the parent of this process and of its parents, nearest first, at most `n`.
pub fn ancestors(n: usize) -> Vec<u32> {
    let mut out = Vec::new();
    let mut pid = unsafe { libc::getppid() };
    while pid > 1 && out.len() < n {
        out.push(pid as u32);
        pid = parent_of(pid);
    }
    out
}

#[cfg(target_os = "macos")]
fn parent_of(pid: libc::pid_t) -> libc::pid_t {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    if got == size { info.pbi_ppid as libc::pid_t } else { 0 }
}

#[cfg(not(target_os = "macos"))]
fn parent_of(_pid: libc::pid_t) -> libc::pid_t {
    0
}

/// `1,2` as process ids; text that is not a number is left out.
pub fn parse(s: &str) -> Vec<u32> {
    s.split(',').filter_map(|p| p.trim().parse().ok()).filter(|p| *p > 1).take(DEPTH).collect()
}

struct Seen {
    session: String,
    /// The place of the process id in the parents of the hook: 0 is its parent.
    depth: usize,
    at: f64,
}

/// The sessions that the hook saw, by the process ids of the parents of the hook.
#[derive(Default)]
pub struct Agents(Mutex<HashMap<u32, Seen>>);

impl Agents {
    /// A prompt of `session` came from a hook with these parents.
    pub fn saw(&self, session: &str, pids: &[u32], at: f64) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= KEPT {
            let cut = at - 86400.0;
            m.retain(|_, s| s.at > cut);
        }
        for (depth, pid) in pids.iter().take(DEPTH).enumerate() {
            m.insert(*pid, Seen { session: session.to_string(), depth, at });
        }
    }

    /// The session of the agent process that started a bridge with these parents. A match needs the agent itself:
    /// the parent of one side is the parent of the other, or is one step above it. Two sessions that only share a
    /// terminal or a launcher further up do not match.
    pub fn session_of(&self, pids: &[u32]) -> Option<String> {
        let m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        pids.iter().take(DEPTH).enumerate()
            .filter_map(|(depth, pid)| m.get(pid).filter(|s| s.depth + depth <= 1))
            .max_by(|a, b| a.at.total_cmp(&b.at))
            .map(|s| s.session.clone())
    }
}

pub fn agents() -> &'static Agents {
    static A: std::sync::OnceLock<Agents> = std::sync::OnceLock::new();
    A.get_or_init(Agents::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_has_a_parent() {
        let a = ancestors(DEPTH);
        assert!(!a.is_empty() && a.len() <= DEPTH && a.iter().all(|p| *p > 1), "{a:?}");
    }

    #[test]
    fn a_bridge_gets_the_session_of_its_own_agent_only() {
        let a = Agents::default();
        // exec form: the agent (100) is the parent of the hook; 50 is the terminal of both agents
        a.saw("s-a", &[100, 50], 1.0);
        a.saw("s-b", &[200, 50], 2.0);
        assert_eq!(a.session_of(&[100, 50]).as_deref(), Some("s-a"));
        assert_eq!(a.session_of(&[200, 50]).as_deref(), Some("s-b"));
        // a third agent with no prompt yet shares only the terminal
        assert_eq!(a.session_of(&[300, 50]), None);
        // the bridge runs under a wrapper (150) of agent 100
        assert_eq!(a.session_of(&[150, 100]).as_deref(), Some("s-a"));
    }

    #[test]
    fn a_hook_under_a_shell_and_a_new_session_of_the_same_agent() {
        let a = Agents::default();
        a.saw("s-a", &[110, 100], 1.0);
        assert_eq!(a.session_of(&[100, 50]).as_deref(), Some("s-a"));
        assert_eq!(a.session_of(&[150, 100]), None, "a wrapper on each side is too far");
        a.saw("s-a2", &[111, 100], 2.0);
        assert_eq!(a.session_of(&[100, 50]).as_deref(), Some("s-a2"));
    }

    #[test]
    fn parse_keeps_real_process_ids() {
        assert_eq!(parse("100, 50,x,1,7"), [100, 50]);
        assert!(parse("").is_empty());
    }
}
