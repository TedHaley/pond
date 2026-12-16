//! Spec test 13: the hook route with a stand-in model and a temp HOME.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use index::{Config, Embed};

use super::*;
use crate::bus::sim::Sim;

/// Words hashed into a unit vector, so that texts that share words are near; `floor` is its prompt floor.
struct Words {
    floor: Option<f32>,
}

fn words_vec(t: &str) -> Vec<f32> {
    let mut v = vec![0f32; 64];
    for w in t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2) {
        v[(w.bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ b as u64) % 64) as usize] += 1.0;
    }
    index::vectors::unit(&v)
}

impl Embed for Words {
    fn embed(&self, texts: &[&str], _query: bool) -> Vec<Vec<f32>> {
        texts.iter().map(|t| words_vec(t)).collect()
    }
    fn dim(&self) -> usize {
        64
    }
    fn memory_prompt_floor(&self) -> Option<f32> {
        self.floor
    }
}

/// The model of the route: loaded or not, its lock, and how often a load was started (once at most, as Gemma's).
struct Model {
    loaded: bool,
    lock: Mutex<()>,
    load_calls: AtomicUsize,
    started: AtomicBool,
}

impl Model {
    fn new(loaded: bool) -> Model {
        Model { loaded, lock: Mutex::new(()), load_calls: AtomicUsize::new(0), started: AtomicBool::new(false) }
    }
}

impl QueryModel for Model {
    fn loaded(&self) -> bool {
        self.loaded
    }
    fn start_load(&self) -> bool {
        self.load_calls.fetch_add(1, Ordering::SeqCst);
        !self.started.swap(true, Ordering::SeqCst)
    }
    fn embed_capped(&self, text: &str, _max_tokens: usize, wait: Duration) -> Result<Vec<f32>, Miss> {
        let _g = embed::try_lock_for(&self.lock, wait).ok_or(Miss::Busy)?;
        Ok(words_vec(text))
    }
}

struct Fixture {
    dir: PathBuf,
    home: PathBuf,
    app: PathBuf,
    ix: Index,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    fn new(name: &str, floor: Option<f32>) -> Fixture {
        // /tmp, so that a project folder's name decodes back to its path
        let dir = PathBuf::from("/tmp").canonicalize().unwrap().join(format!("pond-hook-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        let app = home.join("work/app");
        std::fs::create_dir_all(app.join(".git")).unwrap();
        std::fs::write(app.join(".git/config"), "[remote \"origin\"]\n\turl = git@github.com:me/app.git\n").unwrap();
        std::fs::write(app.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let mem = home.join(".claude/projects").join(family::encode(&app.to_string_lossy())).join("memory");
        std::fs::create_dir_all(&mem).unwrap();
        let file = |name: &str, desc: &str, body: &str| format!(
            "---\nname: {name}\ndescription: \"{desc}\"\nmetadata:\n  node_type: memory\n  type: feedback\n  modified: 2026-11-20T10:00:00.000Z\n---\n\n{body}\n");
        std::fs::write(mem.join("no-hive-no-medallion.md"), file("no-hive-no-medallion",
            "New code: no hive_metastore reads or writes, no bronze silver gold names; blocking in reviews",
            "Never read hive_metastore tables in new code. No bronze, silver or gold names.")).unwrap();
        std::fs::write(mem.join("tabs.md"), file("tabs", "Use tabs in the makefile", "Makefiles need tabs.")).unwrap();
        let cfg = Config::new(serde_json::json!({"skip_temp_sessions": false}), home.clone());
        let ix = Index::memory(Arc::new(Words { floor }), cfg).unwrap();
        ix.sync_sessions(None, None, &|_| {});
        assert_eq!(ix.mem_cache().len(), 2);
        Fixture { dir, home, app, ix }
    }

    fn body(&self, session: &str, prompt: &str) -> Vec<u8> {
        json!({"session_id": session, "cwd": self.app, "transcript_path": "/x/t.jsonl", "prompt": prompt}).to_string().into_bytes()
    }

    fn run(&self, model: &Model, mode: HookMode, body: &[u8]) -> Outcome {
        let env = Env { ix: &self.ix, model, mode, cards: 2, home: &self.home, bus: None, author: reader_name };
        handle(body, Some(&env), Instant::now())
    }

    fn sim(&self) -> Sim {
        Sim::over(self.dir.clone())
    }

    fn run_with_bus(&self, bus: &store::Db, s: &Sim, mode: HookMode, body: &[u8]) -> Outcome {
        let env = Env { ix: &self.ix, model: &Model::new(true), mode, cards: 2, home: &self.home, bus: Some((bus, Some(&s.binds))),
                        author: reader_name };
        handle(body, Some(&env), Instant::now())
    }
}

/// The author name of every session of these tests, in place of the setting and the git user name.
fn reader_name(_cwd: &str) -> String {
    "Ben Okoro".to_string()
}

const HIVE: &str = "should the new table read hive_metastore and use silver gold bronze names";

#[test]
fn no_engine_gives_204() {
    let o = handle(br#"{"session_id":"s","cwd":"/tmp","prompt":"a prompt with enough words in it"}"#, None, Instant::now());
    assert_eq!((o.code, o.body.is_none(), o.log.reason.as_deref()), (204, true, Some("opening")));
    assert!(o.log.parsed);
    let o = handle(b"not json", None, Instant::now());
    assert_eq!(o.code, 204);
    assert!(!o.log.parsed, "garbage is neither bound nor logged");
}

#[test]
fn an_unloaded_model_gives_204_and_starts_one_load() {
    let f = Fixture::new("unloaded", Some(0.3));
    let m = Model::new(false);
    for s in ["unloaded-1", "unloaded-2"] {
        let o = f.run(&m, HookMode::On, &f.body(s, HIVE));
        assert_eq!((o.code, o.log.reason.as_deref()), (204, Some("model_loading")));
    }
    assert_eq!(m.load_calls.load(Ordering::SeqCst), 2, "each prompt asks for the load");
    assert!(m.started.load(Ordering::SeqCst));
}

#[test]
fn a_held_model_lock_gives_204_within_the_wait() {
    let f = Fixture::new("busy", Some(0.3));
    let m = Model::new(true);
    let _held = m.lock.lock().unwrap();
    let t = Instant::now();
    let o = f.run(&m, HookMode::On, &f.body("busy-1", HIVE));
    let took = t.elapsed();
    assert_eq!((o.code, o.log.reason.as_deref()), (204, Some("busy")));
    assert!(took < Duration::from_millis(LOCK_WAIT_MS + 10), "{took:?}");
    assert!(took >= Duration::from_millis(LOCK_WAIT_MS - 5), "it waited for the lock: {took:?}");
    assert!(!usage_row(&o.log).ok);
}

#[test]
fn on_shows_a_card_once_per_session() {
    let f = Fixture::new("on", Some(0.3));
    let m = Model::new(true);
    let o = f.run(&m, HookMode::On, &f.body("on-1", HIVE));
    assert_eq!(o.code, 200, "{:?}", o.log.reason);
    let text = o.body.as_ref().unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    assert_eq!(o.body.as_ref().unwrap()["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
    assert!(text.starts_with(HEADER), "{text}");
    let line = text.lines().nth(1).unwrap();
    assert!(line.starts_with("- no-hive-no-medallion (feedback, 2026-11-20): New code: no hive_metastore"), "{line}");
    assert!(line.ends_with("/memory/no-hive-no-medallion.md") && line.contains(" ~/.claude/projects/"), "{line}");
    assert!(text.chars().count() <= HOOK_OUT_CHARS && text.lines().skip(1).all(|l| l.chars().count() <= CARD_CHARS));
    assert!(!text.contains("tabs"), "a memory below the floor is not shown: {text}");
    assert_eq!(o.log.hits.len(), 1);
    // the same session: already shown, nothing now; another session sees it
    let again = f.run(&m, HookMode::On, &f.body("on-1", HIVE));
    assert_eq!((again.code, again.log.reason.as_deref()), (204, Some("no_hits")));
    assert_eq!(f.run(&m, HookMode::On, &f.body("on-2", HIVE)).code, 200);
    // nothing near: 204
    let none = f.run(&m, HookMode::On, &f.body("on-3", "please rename this variable to something clearer now"));
    assert_eq!((none.code, none.log.reason.as_deref()), (204, Some("no_hits")));
}

#[test]
fn shadow_never_answers_with_a_body_and_logs_what_it_would_show() {
    let f = Fixture::new("shadow", Some(0.3));
    let m = Model::new(true);
    let o = f.run(&m, HookMode::Shadow, &f.body("shadow-1", HIVE));
    assert_eq!((o.code, o.body.is_none(), o.log.reason.as_deref()), (204, true, Some("shadow")));
    assert_eq!(o.log.hits.len(), 1);
    // shadow keeps its own record: a later "on" prompt of the session still shows the card
    assert_eq!(f.run(&m, HookMode::On, &f.body("shadow-1", HIVE)).code, 200);
    // without a measured floor, shadow ranks with the sweep's start value and still shows nothing
    let g = Fixture::new("shadow-nofloor", None);
    let o = g.run(&m, HookMode::Shadow, &g.body("shadow-2", HIVE));
    assert_eq!((o.code, o.body.is_none()), (204, true));
    assert!(matches!(o.log.reason.as_deref(), Some("shadow" | "no_hits")));
    // usage row: source hook, would_show, no prompt text
    let row = usage_row(&f.run(&m, HookMode::Shadow, &f.body("shadow-3", HIVE)).log);
    assert_eq!((row.source, row.tool.as_str()), ("hook", "hook_prompt"));
    assert_eq!(row.session_id.as_deref(), Some("shadow-3"));
    let results = row.results.clone().unwrap();
    assert!(results["would_show"][0][0].as_str().unwrap().ends_with("/no-hive-no-medallion"));
    assert_eq!(row.args["mode"], "shadow");
    assert_eq!(row.args["chars"], HIVE.chars().count());
    assert!(!row.args.to_string().contains("hive_metastore"));
    assert!(row.laps.as_ref().unwrap()["embed"].is_number() && row.laps.as_ref().unwrap()["rank"].is_number());
    // written to a usage log and read back by the stats
    let db = crate::usage::open(&f.dir.join("store.db")).unwrap();
    crate::usage::record_in(&db, row);
    let rows = crate::usage::hook_rows_in(&db, store::now() - 60.0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].mode.as_deref(), Some("shadow"));
    let s = crate::stats::hook_summary(&rows, &[("shadow-3".into(), rows[0].ids[0].clone(), store::now())], store::now() + 1.0);
    assert_eq!(s["day"]["shadow_would_show"], 1);
    assert_eq!(s["day"]["shown"], 0);
    assert_eq!(s["day"]["opened_after_would_show"], json!({"opened": 1, "of": 1}));
}

#[test]
fn off_uncalibrated_and_skips_give_204() {
    let f = Fixture::new("modes", None);
    let m = Model::new(true);
    let reason = |mode, body: &[u8]| f.run(&m, mode, body).log.reason;
    assert_eq!(reason(HookMode::Off, &f.body("m-1", HIVE)).as_deref(), Some("off"));
    assert_eq!(reason(HookMode::On, &f.body("m-1", HIVE)).as_deref(), Some("uncalibrated"));
    assert_eq!(reason(HookMode::On, &f.body("m-1", "yes")).as_deref(), Some("short"));
    assert_eq!(reason(HookMode::On, &f.body("m-1", "/review this pull request please now")).as_deref(), Some("slash_command"));
    let code = "fix this:\n```\nlet x = 1;\nlet y = 2;\nlet z = x + y;\n```\n{}[]();;;===";
    let g = Fixture::new("modes-on", Some(0.3));
    assert_eq!(g.run(&m, HookMode::On, &g.body("m-2", code)).log.reason.as_deref(), Some("short_query"));
}

#[test]
fn off_writes_no_usage_row_for_skipped_prompts_or_while_opening() {
    let f = Fixture::new("off-rows", None);
    let m = Model::new(true);
    let o = f.run(&m, HookMode::Off, &f.body("off-1", "yes"));
    assert_eq!(o.log.reason.as_deref(), Some("off"), "off comes before the skip rules");
    let body = br#"{"session_id":"s","cwd":"/tmp","prompt":"a prompt with enough words in it"}"#;
    let o = handle_opening(body, HookMode::Off, Instant::now());
    assert_eq!((o.code, o.log.reason.as_deref(), o.log.mode), (204, Some("off"), Some(HookMode::Off)));
    assert!(o.log.parsed, "the session is still bound");
    assert_eq!(handle_opening(body, HookMode::Shadow, Instant::now()).log.reason.as_deref(), Some("opening"));
}

#[test]
fn a_card_left_out_for_room_is_not_recorded_as_shown() {
    let f = Fixture::new("room", Some(0.3));
    let mem = f.home.join(".claude/projects").join(family::encode(&f.app.to_string_lossy())).join("memory");
    let words = "zebra quokka narwhal pangolin axolotl capybara";
    for i in 0..3 {
        let name = format!("animal-rule-number-{i}-with-a-long-name-here");
        let desc = format!("{words} {}", "rule detail ".repeat(14));
        std::fs::write(mem.join(format!("{name}.md")), format!(
            "---\nname: {name}\ndescription: \"{desc}\"\nmetadata:\n  node_type: memory\n  type: feedback\n  modified: 2026-11-2{i}T10:00:00.000Z\n---\n\n{words}\n")).unwrap();
    }
    f.ix.sync_sessions(None, None, &|_| {});
    assert_eq!(f.ix.mem_cache().len(), 5);
    let m = Model::new(true);
    let env = Env { ix: &f.ix, model: &m, mode: HookMode::On, cards: 3, home: &f.home, bus: None, author: reader_name };
    let prompt = format!("which rule covers {words} today");
    let o = handle(&f.body("room-1", &prompt), Some(&env), Instant::now());
    assert_eq!(o.code, 200, "{:?}", o.log.reason);
    let text = o.body.as_ref().unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    let shown = text.lines().skip(1).count();
    assert!(text.chars().count() <= HOOK_OUT_CHARS && shown == 2, "{text}");
    assert_eq!(o.log.hits.len(), 2, "only the cards sent are logged as shown");
    // the third, left out for room, comes on the next prompt of the session
    let again = handle(&f.body("room-1", &prompt), Some(&env), Instant::now());
    assert_eq!(again.code, 200, "{:?}", again.log.reason);
    assert_eq!(again.log.hits.len(), 1);
    assert!(o.log.hits.iter().all(|h| h.0 != again.log.hits[0].0));
}

#[test]
fn a_client_with_no_time_left_gets_nothing_and_nothing_is_recorded() {
    let f = Fixture::new("deadline", Some(0.3));
    let m = Model::new(true);
    let mut late: Value = serde_json::from_slice(&f.body("late-1", HIVE)).unwrap();
    late["deadline_ms"] = json!(SEND_MARGIN_MS);
    let o = f.run(&m, HookMode::On, late.to_string().as_bytes());
    assert_eq!((o.code, o.log.reason.as_deref()), (204, Some("budget")));
    assert!(o.log.hits.is_empty());
    // the session was not marked: with time left, it gets the card
    let mut ok = late.clone();
    ok["deadline_ms"] = json!(100);
    assert_eq!(budget_of(&ok), Duration::from_millis(SERVER_BUDGET_MS));
    assert_eq!(budget_of(&json!({"deadline_ms": 40})), Duration::from_millis(40 - SEND_MARGIN_MS));
    assert_eq!(f.run(&m, HookMode::On, ok.to_string().as_bytes()).code, 200);
}

#[test]
fn on_adds_the_messages_of_other_agents_one_time() {
    const PLAIN: &str = "please rename this variable to something clearer now";
    let f = Fixture::new("bus", Some(0.3));
    let s = f.sim();
    let bus = crate::bus::open(&f.dir.join("bus.db")).unwrap();
    let repo = s.repo();
    let from = crate::bus::Reader { session: Some("bus-a".into()), ..Default::default() };
    let post = |text: &str| crate::bus::post(&bus, &crate::bus::Post {
        from: &from, repo: &repo, client: "claude-code", kind: "decision", text, files: vec!["src/retry.rs".into()],
        branch: Some("main".into()), reply_to: None,
    }, store::now() as i64).unwrap();
    post("the retry queue uses backoff");
    for session in ["bus-a", "bus-b"] {
        s.prompt(session, PLAIN, store::now() as i64);
    }
    // off shows nothing, and a prompt that the skip rules leave out gets nothing
    let o = f.run_with_bus(&bus, &s, HookMode::Off, &f.body("bus-b", PLAIN));
    assert_eq!((o.code, o.body.is_none(), o.log.messages), (204, true, 0));
    // shadow holds back memory cards only
    let o = f.run_with_bus(&bus, &s, HookMode::Shadow, &f.body("bus-shadow", PLAIN));
    assert_eq!((o.code, o.log.messages), (200, 1));
    let mut sub: Value = serde_json::from_slice(&f.body("bus-b", PLAIN)).unwrap();
    sub["agent_id"] = json!("agent-1");
    let o = f.run_with_bus(&bus, &s, HookMode::On, sub.to_string().as_bytes());
    assert_eq!((o.code, o.log.reason.as_deref()), (204, Some("subagent")));
    // no time left: nothing goes out, and no mark is stored
    let mut late: Value = serde_json::from_slice(&f.body("bus-b", PLAIN)).unwrap();
    late["deadline_ms"] = json!(SEND_MARGIN_MS);
    let o = f.run_with_bus(&bus, &s, HookMode::On, late.to_string().as_bytes());
    assert_eq!((o.code, o.log.messages), (204, 0));
    // the sender gets no card of messages: only the other active session
    let own = f.run_with_bus(&bus, &s, HookMode::On, &f.body("bus-a", PLAIN));
    assert_eq!((own.code, own.log.messages, own.log.reason.as_deref()), (200, 0, Some("no_hits")));
    let text = own.body.as_ref().unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    assert!(text.starts_with(crate::bus::presence::ROSTER_HEADER) && !text.contains("Messages from other agents"), "{text}");
    // another session of the repo gets the card, with no memory card and no model call for it
    let o = f.run_with_bus(&bus, &s, HookMode::On, &f.body("bus-b", PLAIN));
    assert_eq!((o.code, o.log.messages, o.log.reason.as_deref()), (200, 1, Some("no_hits")));
    let text = o.body.as_ref().unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    assert!(text.starts_with("Messages from other agents"), "{text}");
    let (mail, roster) = text.split_once("\n\n").unwrap();
    assert!(mail.ends_with("claude-code bus-a@main decision [m1]: the retry queue uses backoff (files: src/retry.rs)"), "{text}");
    assert!(roster.starts_with(crate::bus::presence::ROSTER_HEADER), "{text}");
    assert_eq!(usage_row(&o.log).args["messages"], 1);
    assert!(o.log.laps.contains_key("messages"));
    let again = f.run_with_bus(&bus, &s, HookMode::On, &f.body("bus-b", PLAIN));
    assert_eq!((again.code, again.log.messages), (204, 0));
    // with a memory card, the messages come after it
    post("the login form moves to src/auth");
    let o = f.run_with_bus(&bus, &s, HookMode::On, &f.body("bus-c", HIVE));
    let text = o.body.as_ref().unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    assert!(text.starts_with(HEADER) && text.contains("\n\nMessages from other agents"), "{text}");
    assert!(text.contains("[m1]: the retry queue") && text.contains("[m2]: the login form moves to src/auth (files: src/retry.rs)\n\n"), "{text}");
    assert_eq!((o.log.hits.len(), o.log.messages, o.log.reason.as_deref()), (1, 2, None));
}

#[test]
fn a_decision_of_another_session_comes_one_time_as_a_card_when_the_prompt_matches_it() {
    const TASK: &str = "please add a retry queue for the failed webhook deliveries";
    const PLAIN: &str = "please rename this variable to something clearer now";
    let f = Fixture::new("decide", Some(0.3));
    let s = f.sim();
    let bus = crate::bus::open(&f.dir.join("bus.db")).unwrap();
    let ana = crate::bus::Who {
        reader: crate::bus::Reader { session: Some("dec-a".into()), ..Default::default() }, repo: Some(s.repo()),
        cwd: f.app.to_string_lossy().into_owned(), client: "codex".into(), branch: Some("main".into()),
    };
    let fields = json!({"kind": "decision", "text": "Do not add a retry queue.", "why": "The webhook sender retries already.",
                        "evidence": ["pond://session/codex:dec-a#2", "src/webhook.rs:88"]});
    crate::decide::post(&s.binds, &bus, &ana, fields.as_object().unwrap(), "Ana Ito", store::now() as i64).unwrap();
    for session in ["dec-a", "dec-b", "dec-c"] {
        s.prompt(session, PLAIN, store::now() as i64);
    }
    let text_of = |o: &Outcome| o.body.as_ref().map(|b| b["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string()).unwrap_or_default();
    let marks = || bus.read(|c| c.query_row("SELECT count(*) FROM seen WHERE other = 'decision'", [], |r| r.get::<_, i64>(0))).unwrap();

    // no time left: nothing goes out and no mark is stored, so the card comes with the next prompt
    let mut late: Value = serde_json::from_slice(&f.body("dec-b", TASK)).unwrap();
    late["deadline_ms"] = json!(SEND_MARGIN_MS);
    assert_eq!((f.run_with_bus(&bus, &s, HookMode::On, late.to_string().as_bytes()).code, marks()), (204, 0));

    let o = f.run_with_bus(&bus, &s, HookMode::On, &f.body("dec-b", TASK));
    let text = text_of(&o);
    assert_eq!((o.code, o.log.messages, marks()), (200, 1, 1), "{text}");
    assert!(o.log.ms < SERVER_BUDGET_MS as f64, "{} ms", o.log.ms);
    assert!(text.starts_with(crate::decide::CARD_HEADER), "{text}");
    assert!(text.contains("\n- Ana Ito decided on ") && text.contains(": Do not add a retry queue. Why: The webhook sender retries already. \
                           Evidence: pond://session/codex:dec-a#2, src/webhook.rs:88\n  [d_"), "{text}");
    assert!(text.contains(index::decided::ADVICE), "{text}");
    assert!(!text.contains("Messages from other agents"), "the message of the record gets no second line: {text}");
    let again = f.run_with_bus(&bus, &s, HookMode::On, &f.body("dec-b", TASK));
    assert_eq!((again.code, marks()), (204, 1), "{}", text_of(&again));

    // a prompt about another subject gets the message, and a later prompt about the subject gets the card one time
    let o = f.run_with_bus(&bus, &s, HookMode::On, &f.body("dec-c", PLAIN));
    let text = text_of(&o);
    assert!(text.starts_with("Messages from other agents") && text.contains("decision [m1]: Ana Ito decided: Do not add a retry queue. Why:"), "{text}");
    assert!(!text.contains(crate::decide::CARD_HEADER), "{text}");
    let text = text_of(&f.run_with_bus(&bus, &s, HookMode::On, &f.body("dec-c", TASK)));
    assert!(text.starts_with(crate::decide::CARD_HEADER) && !text.contains("Messages from other agents"), "{text}");
    assert_eq!(f.run_with_bus(&bus, &s, HookMode::On, &f.body("dec-c", TASK)).code, 204);

    // the session that made the decision gets no card of it
    let own = text_of(&f.run_with_bus(&bus, &s, HookMode::On, &f.body("dec-a", TASK)));
    assert!(!own.contains(crate::decide::CARD_HEADER) && !own.contains("Ana Ito decided"), "{own}");
}

#[test]
fn the_first_prompt_gets_the_other_sessions_with_the_task_that_their_transcripts_show() {
    const TASK: &str = "In client.py, make fetch() retry when a request fails.";
    const SECOND: &str = "now add a request timeout setting to fetch() as well";
    const THIRD: &str = "and document the client settings in README.md";
    let f = Fixture::new("presence", Some(0.3));
    let s = f.sim();
    let bus = crate::bus::open(&f.dir.join("bus.db")).unwrap();
    let now = || store::now() as i64;
    let rows = || bus.read(|c| c.query_row("SELECT count(*) FROM seen", [], |r| r.get::<_, i64>(0))).unwrap();
    let text_of = |o: &Outcome| o.body.as_ref().map(|b| b["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string());
    s.prompt("p-a", TASK, now());
    assert_eq!(f.run_with_bus(&bus, &s, HookMode::Shadow, &f.body("p-a", TASK)).code, 204, "the only session of the repo gets nothing");
    for prompt in ["/compact keep the decisions about the retry", "<task-notification>a task ended</task-notification>", "yes"] {
        s.prompt("p-a", prompt, now());
    }
    s.prompt("p-b", SECOND, now());
    assert_eq!((f.run_with_bus(&bus, &s, HookMode::Off, &f.body("p-b", SECOND)).code, rows()), (204, 0), "the mode off sends and stores nothing");
    let o = f.run_with_bus(&bus, &s, HookMode::Shadow, &f.body("p-b", SECOND));
    assert_eq!((o.code, o.log.messages), (200, 0));
    assert_eq!(text_of(&o).unwrap(), format!("{}\n- claude-code p-a@main, active less than 1 min ago, works on: {TASK}", crate::bus::presence::ROSTER_HEADER),
               "a slash command, a prompt of Claude Code itself and a short prompt are not the task");
    s.prompt("p-b", THIRD, now());
    assert_eq!(f.run_with_bus(&bus, &s, HookMode::Shadow, &f.body("p-b", THIRD)).code, 204);
    let text = text_of(&f.run_with_bus(&bus, &s, HookMode::Shadow, &f.body("p-a", "thank you, now run the tests again"))).unwrap();
    assert!(text.contains(&format!("- claude-code p-b@main, active less than 1 min ago, works on: {SECOND} | now: {THIRD}")),
            "the first prompt stays the task, and the last one is the second part: {text}");
}

#[test]
fn a_prompt_in_a_folder_that_is_in_no_repo_gets_no_card() {
    let f = Fixture::new("no-repo", Some(0.3));
    let s = f.sim();
    let bus = crate::bus::open(&f.dir.join("bus.db")).unwrap();
    let plain = f.home.join("notes");
    std::fs::create_dir_all(&plain).unwrap();
    let body = |session: &str, cwd: &PathBuf, prompt: &str| {
        let mut v: Value = serde_json::from_slice(&f.body(session, prompt)).unwrap();
        v["cwd"] = json!(cwd.to_string_lossy());
        v.to_string().into_bytes()
    };
    for (session, cwd) in [("n-a", &plain), ("n-b", &plain), ("n-c", &f.home)] {
        s.bind_in(session, cwd, store::now() as i64);
        s.prompt(session, "make the export of the report retry when it fails", store::now() as i64);
        let o = f.run_with_bus(&bus, &s, HookMode::Shadow, &body(session, cwd, "make the export of the report retry when it fails"));
        assert_eq!((o.code, o.log.messages), (204, 0), "{session}");
    }
    let rows: i64 = bus.read(|c| c.query_row("SELECT count(*) FROM seen", [], |r| r.get(0))).unwrap();
    assert_eq!(rows, 0, "sessions of the same plain folder, and of the home folder, are not in one channel");
}

#[test]
fn skip_rules() {
    let v = |p: &str| json!({"prompt": p, "cwd": "/w", "session_id": "s"});
    assert_eq!(skip_reason(&v("fix the failing test in parsers.rs")), None);
    assert_eq!(skip_reason(&v("yes")), Some("short"));
    assert_eq!(skip_reason(&v("ok do it now")), Some("short"), "4 words but under 24 characters");
    assert_eq!(skip_reason(&v("/cmd with some arguments here")), Some("slash_command"));
    assert_eq!(skip_reason(&v("<task-notification>done</task-notification> and more words")), Some("own_tag"));
    assert_eq!(skip_reason(&v("<system-reminder>x</system-reminder> and more words here")), Some("own_tag"));
    assert_eq!(skip_reason(&v("<command-name>x</command-name> and more words here")), Some("own_tag"));
    assert_eq!(skip_reason(&v("see <b>this</b> tag and some more words")), None);
    assert_eq!(skip_reason(&v("results: <task-notification> came in with more words")), Some("own_tag"));
    assert_eq!(skip_reason(&json!({"prompt": "fix the failing test in parsers.rs", "agent_id": "a1", "cwd": "/w"})), Some("subagent"));
    assert_eq!(skip_reason(&json!({"prompt": "fix the failing test in parsers.rs"})), Some("no_cwd"));
    assert_eq!(skip_reason(&json!("x")), Some("not_json"));
}

#[test]
fn query_text_drops_code_and_symbol_lines() {
    assert_eq!(query_text("fix  the\n```rust\nfn x() {}\n```\nparser   bug\n{}[]();;\n12345 678"), "fix the parser bug");
    assert_eq!(query_text("a/b/c.rs:12 crashes on start"), "a/b/c.rs:12 crashes on start");
}

/// A measure on the real model, not a check: the hook's query wait while indexing runs in the Darwin background
/// band, as the daemon runs it. `cargo test --release --bin pond query_wait -- --ignored --nocapture`.
#[test]
#[ignore]
fn query_wait_under_background_indexing() {
    let Some(folder) = embed::files::model_folder(embed::MODEL) else { return };
    let e = Arc::new(embed::Embedder::load(&folder, &[]).unwrap());
    for (cap, bg) in [(0usize, false), (0, true), (embed::MAX_TOKENS, false), (embed::MAX_TOKENS, true)] {
        e.set_bulk_call_tokens(cap);
        let stop = Arc::new(AtomicBool::new(false));
        let (bulk, s) = (e.clone(), stop.clone());
        let worker = std::thread::spawn(move || {
            if bg {
                // SAFETY: changes only the priority of the calling thread
                unsafe { libc::setpriority(libc::PRIO_DARWIN_THREAD, 0, libc::PRIO_DARWIN_BG) };
            }
            let texts: Vec<String> = (0..8).map(|i| format!("{i} {}", "fn index_code_chunk(text: &str) -> Vec<f32> { body } ".repeat(60))).collect();
            let mut calls = 0;
            while !s.load(Ordering::SeqCst) {
                bulk.embed_model_texts(&texts).unwrap();
                calls += 1;
            }
            calls
        });
        std::thread::sleep(Duration::from_millis(300));
        let mut waits = Vec::new();
        let mut busy = 0;
        for i in 0..40 {
            let t = Instant::now();
            match e.embed_query_capped(&format!("query number {i} about the hook and memory files"), HOOK_QUERY_TOKENS, Duration::from_millis(LOCK_WAIT_MS)).unwrap() {
                Some(_) => waits.push(t.elapsed().as_secs_f64() * 1000.0),
                None => busy += 1,
            }
            std::thread::sleep(Duration::from_millis(53));
        }
        stop.store(true, Ordering::SeqCst);
        let calls = worker.join().unwrap();
        waits.sort_by(f64::total_cmp);
        let q = |p: f64| waits.get(((p * waits.len() as f64).ceil() as usize).saturating_sub(1)).copied().unwrap_or(0.0);
        eprintln!("cap {cap} background {bg}: busy {busy}/40, query ms p50 {:.1} p95 {:.1} max {:.1}, bulk slices {calls}",
                  q(0.5), q(0.95), q(1.0));
    }
}

#[test]
fn a_long_description_is_cut_to_the_card_size() {
    let mem = memory::Mem {
        id: "claude:memory/-x/m".into(), name: "m".into(), description: "word ".repeat(100), path: "/h/.claude/projects/-x/memory/m.md".into(),
        modified: Some("2026-12-01T00:00:00Z".into()), family: Some("github.com/me/other".into()), ..Default::default()
    };
    let h = MemHit { mem, sem: 0.9, gate: 0.9, order: 0.9, same_family: false, stale: true };
    let c = card(&h, Some("github.com/me/app"), Path::new("/h"));
    assert!(c.chars().count() <= CARD_CHARS, "{}", c.chars().count());
    assert!(c.starts_with("- m (2026-12-01 · other): word word"), "{c}");
    assert!(c.ends_with("… (status may be stale) ~/.claude/projects/-x/memory/m.md"), "{c}");
}
