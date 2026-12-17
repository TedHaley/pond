//! `open`: run a command in a new tab of a terminal app, or show the pane where a session still runs. The app is
//! the one that this terminal runs in, or the one where the session ran (see `origin`).

use std::process::Command;

use serde_json::Value;

/// A terminal app that pond can open a tab in.
#[derive(Debug, PartialEq)]
pub enum App {
    Tmux,
    Rex,
    Orca,
    ITerm,
    Terminal,
    Ghostty,
    Unknown(String),
}

impl App {
    fn known(&self) -> bool {
        !matches!(self, App::Unknown(_))
    }
}

/// The app that this terminal runs in, from the environment of the terminal. tmux comes first: a tmux pane keeps
/// the TERM_PROGRAM of the app that started tmux, and the new tab must be a tmux window.
pub fn app(var: impl Fn(&str) -> Option<String>) -> App {
    if var("TMUX").is_some_and(|v| !v.is_empty()) {
        return App::Tmux;
    }
    match var("TERM_PROGRAM").unwrap_or_default().as_str() {
        "rex" => App::Rex,
        "Orca" => App::Orca,
        "iTerm.app" => App::ITerm,
        "Apple_Terminal" => App::Terminal,
        "ghostty" => App::Ghostty,
        other => App::Unknown(other.to_string()),
    }
}

/// The app where a session ran, from its origin record. The record has the same facts as the environment, under
/// its own keys.
pub fn app_of(origin: &Value) -> App {
    app(|k| {
        let key = match k {
            "TMUX" => "tmux",
            "TERM_PROGRAM" => "term",
            _ => return None,
        };
        origin[key].as_str().map(String::from)
    })
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    output(cmd, args).map(|_| ())
}

/// What `cmd` printed on success.
fn output(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let text = String::from_utf8_lossy(if out.stderr.is_empty() { &out.stdout } else { &out.stderr }).trim().to_string();
    Err(if text.is_empty() { format!("{cmd} failed") } else { text })
}

/// A string as an AppleScript literal.
fn apple(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The `rex` program. A process that no Rex terminal started, such as the menu bar app, has no REX_BIN_DIR, so the
/// folder in the origin record comes first.
fn rex(origin: &Value) -> String {
    origin["rex_bin_dir"].as_str().map(String::from).or_else(|| std::env::var("REX_BIN_DIR").ok())
        .map_or("rex".to_string(), |d| format!("{d}/rex"))
}

/// Which app gets the tab. `there`: the app where the session ran comes first. If not, the app of this terminal
/// comes first, and the app of the session is for a caller that runs in no known terminal.
fn pick(here: App, origin: &Value, there: bool) -> App {
    let stored = app_of(origin);
    match (there, stored.known(), here.known()) {
        (true, true, _) | (false, true, false) => stored,
        _ => here,
    }
}

/// Run `command` in a new tab with `title`. Ok is the name of the app. Err says why no tab opened.
pub fn tab(command: &str, title: &str, origin: &Value, there: bool) -> Result<&'static str, String> {
    let var = |k: &str| std::env::var(k).ok();
    match pick(app(var), origin, there) {
        App::Tmux => run("tmux", &["new-window", "-n", title, command]).map(|_| "tmux"),
        App::Rex => {
            let rex = rex(origin);
            let session = origin["rex_session"].as_str().map(String::from).or_else(|| var("REX_SESSION"));
            // The Rex session of an earlier day can be gone. Then the tab goes to the session that Rex chooses.
            let session = session.filter(|s| !s.is_empty());
            let new = |s: Option<&str>| {
                let mut args = vec!["run", "--json", "--label", title, "--interactive"];
                if let Some(s) = s {
                    args.extend(["-s", s]);
                }
                args.extend(["--", "sh", "-c", command]);
                output(&rex, &args)
            };
            let (out, session) = match session.as_deref().map(|s| new(Some(s))) {
                Some(Ok(o)) => (o, session),
                _ => (new(None)?, None),
            };
            // The label of `run` names the pane. The tab shows the label of the window, so pond names it too.
            let created: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
            if let Some(w) = created["window_id"].as_str() {
                let mut args = vec!["window", "rename"];
                if let Some(s) = session.as_deref() {
                    args.extend(["-s", s]);
                }
                args.extend([w, title]);
                let _ = run(&rex, &args);
            }
            Ok("Rex")
        }
        App::Orca => {
            let dir = origin["orca_bin_dir"].as_str().map(String::from).or_else(|| var("ORCA_CLI_BIN_DIR"));
            let orca = dir.map_or("orca".to_string(), |d| format!("{d}/orca"));
            run(&orca, &["terminal", "create", "--title", title, "--command", command, "--focus"]).map(|_| "Orca")
        }
        App::ITerm => run("osascript", &["-e", &format!(
            "tell application \"iTerm\"\n tell current window\n  create tab with default profile\n  tell current session to write text {}\n end tell\nend tell",
            apple(command))]).map(|_| "iTerm"),
        App::Terminal => run("osascript", &["-e", &format!("tell application \"Terminal\"\n activate\n do script {}\nend tell", apple(command))])
            .map(|_| "Terminal"),
        // Ghostty 1.4 and later: the shell of the new tab gets the command as typed input, as in iTerm.
        App::Ghostty => run("osascript", &["-e", &format!(
            "tell application \"Ghostty\"\n set cfg to new surface configuration\n set initial input of cfg to {} & linefeed\n \
             if (count of windows) > 0 then\n  new tab in front window with configuration cfg\n else\n  new window with configuration cfg\n end if\n \
             activate\nend tell", apple(command))]).map(|_| "Ghostty"),
        App::Unknown(name) => Err(if name.is_empty() { "this terminal does not say which app it runs in".to_string() }
                                  else { format!("pond cannot open a tab in {name}") }),
    }
}

/// Show the pane where the session of `origin` still runs. A second `resume` of a session that runs makes a copy of
/// it, so the caller tries this first. Err when the session does not run, or when its app has no command for this.
pub fn focus(origin: &Value) -> Result<&'static str, String> {
    if origin["open"] != true {
        return Err("the session does not run".into());
    }
    match app_of(origin) {
        App::Rex => {
            let block = origin["rex_block"].as_str().ok_or("the record has no Rex pane")?;
            let mut args = vec!["focus"];
            if let Some(s) = origin["rex_session"].as_str() {
                args.extend(["-s", s]);
            }
            args.push(block);
            run(&rex(origin), &args).map(|_| "Rex")
        }
        App::Tmux => {
            let pane = origin["tmux_pane"].as_str().ok_or("the record has no tmux pane")?;
            run("tmux", &["select-window", "-t", pane]).and_then(|_| run("tmux", &["select-pane", "-t", pane])).map(|_| "tmux")
        }
        // The agent is the foreground process of its Ghostty terminal, so the terminal's pid is the agent's pid.
        App::Ghostty => {
            let pid = origin["agent_pid"].as_u64().ok_or("the record has no agent pid")?;
            run("osascript", &["-e", &format!(
                "tell application \"Ghostty\"\n repeat with t in terminals\n  if pid of t is {pid} then\n   focus t\n   activate\n   return\n  end if\n \
                 end repeat\nend tell\nerror \"no Ghostty terminal runs the session\"")]).map(|_| "Ghostty")
        }
        other => Err(format!("pond cannot show a pane in {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn app_comes_from_the_environment_and_tmux_wins() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| p.1.to_string());
        assert_eq!(app(env(&[("TERM_PROGRAM", "iTerm.app")])), App::ITerm);
        assert_eq!(app(env(&[("TERM_PROGRAM", "Apple_Terminal")])), App::Terminal);
        assert_eq!(app(env(&[("TERM_PROGRAM", "Orca")])), App::Orca);
        assert_eq!(app(env(&[("TERM_PROGRAM", "rex")])), App::Rex);
        assert_eq!(app(env(&[("TERM_PROGRAM", "iTerm.app"), ("TMUX", "/tmp/tmux-501/default,1,0")])), App::Tmux);
        assert_eq!(app(env(&[("TERM_PROGRAM", "ghostty")])), App::Ghostty);
        assert_eq!(app(env(&[("TERM_PROGRAM", "WezTerm")])), App::Unknown("WezTerm".into()));
        assert_eq!(app(env(&[])), App::Unknown(String::new()));
    }

    #[test]
    fn apple_literal_keeps_quotes_and_backslashes() {
        assert_eq!(apple(r#"cd '/a b' && claude "x\y""#), r#""cd '/a b' && claude \"x\\y\"""#);
    }

    #[test]
    fn the_app_of_the_session_is_first_only_when_asked_or_when_this_terminal_is_unknown() {
        let rex = json!({"term": "rex"});
        assert_eq!(app_of(&rex), App::Rex);
        assert_eq!(app_of(&json!({"term": "iTerm.app", "tmux": "/tmp/t,1,0"})), App::Tmux);
        assert_eq!(pick(App::ITerm, &rex, false), App::ITerm);
        assert_eq!(pick(App::ITerm, &rex, true), App::Rex);
        assert_eq!(pick(App::Unknown(String::new()), &rex, false), App::Rex);
        assert_eq!(pick(App::Terminal, &json!({"term": "ghostty"}), true), App::Ghostty);
        assert_eq!(pick(App::Terminal, &json!({"term": "WezTerm"}), true), App::Terminal);
        assert_eq!(pick(App::Terminal, &Value::Null, true), App::Terminal);
    }

    /// Opens a real Ghostty tab: `cargo test ghostty_tab -- --ignored`.
    #[test]
    #[ignore]
    fn ghostty_tab() {
        assert_eq!(tab("echo pond-ghostty-test > /tmp/pond-ghostty-test", "test", &json!({"term": "ghostty"}), true), Ok("Ghostty"));
    }

    /// Opens a real Rex tab named "pond tab test", in the session of REX_SESSION: `cargo test rex_tab -- --ignored`.
    #[test]
    #[ignore]
    fn rex_tab() {
        assert_eq!(tab("sleep 20", "pond tab test", &json!({"term": "rex"}), true), Ok("Rex"));
    }

    /// Shows a real Ghostty terminal: `POND_TEST_PID=<pid> cargo test ghostty_focus -- --ignored`.
    #[test]
    #[ignore]
    fn ghostty_focus() {
        let pid: u64 = std::env::var("POND_TEST_PID").unwrap().parse().unwrap();
        assert_eq!(focus(&json!({"term": "ghostty", "agent_pid": pid, "open": true})), Ok("Ghostty"));
        assert!(focus(&json!({"term": "ghostty", "agent_pid": 1, "open": true})).is_err());
    }

    #[test]
    fn focus_needs_a_session_that_runs() {
        assert!(focus(&json!({"term": "rex", "rex_block": "block:1", "open": false})).is_err());
        assert!(focus(&json!({"term": "iTerm.app", "open": true})).is_err());
    }
}
