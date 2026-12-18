# pond

<!-- mcp-name: io.github.TedHaley/pond -->

[![Release](https://img.shields.io/github/v/release/TedHaley/pond)](https://github.com/TedHaley/pond/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform: macOS](https://img.shields.io/badge/platform-macOS%20%28Apple%20Silicon%29-lightgrey.svg)](https://pond.wiki)

pond is a context engineering tool for coding agents. It makes your agents faster and makes them use fewer
tokens, and it keeps your work together across agent sessions as thoughts. It works with any agent that
connects over MCP.

It has four parts:

- **A background indexer.** It indexes your code, documents and agent sessions on your Mac. It runs at background
  priority and starts work only on file events.
- **An MCP server** for your agents: search (`search`, `read`, `similar`, `repo`, `index_folder`), work across sessions (`thoughts`,
  `recall`, `name_thought`, `decisions`), memory (`remember`, `forget`, `memory`, `record_state`), parallel sessions (`post`, `inbox`) and artifacts
  (`publish_artifact`, `artifacts`, `read_artifact`, `delete_artifact`).
- **Four skills.** `pond-search` tells agents when a search is better than grep. `pond-thoughts` tells them
  how to show your thoughts. `pond-memory` tells them how to save and find memories. `pond-messages` tells them
  how to work with other sessions in the same repo.
- **Two hooks in Claude Code.** When you run more than one session in a repo, each session gets what the others
  work on, the result of their turns, and a warning when another session changed the file that it edits. pond
  reads this from the session transcripts.
- **A menu bar item** that shows the state, the counts of your records and the net savings of your queries. It
  continues one of your newest thoughts in a new terminal tab, and it opens the settings. When a new release is
  available, it shows a dot and "Update to pond X". The update replaces the app and the program, and keeps your
  index and settings.

Everything stays on your Mac. pond has one model, EmbeddingGemma, for the embeddings. It has no text model.

The command and the MCP server have the name `pond`.

## Install

pond needs a Mac with Apple silicon and macOS 14 or later.

```bash
curl -fsSL https://pond.wiki/install.sh | sh
```

`pond install` adds the `pond` command link, a LaunchAgent, the MCP server for each agent that it finds, the skills, the memory block in
`~/.claude/CLAUDE.md` and the prompt hook in shadow mode. `pond uninstall --purge` removes all of them and the
index.

The repo is also an Agent Plugin ([agent-plugins.org](https://agent-plugins.org/specification), version 1.0.0).
`plugin.json`, `mcp.json` and `skills/` are at the repo root. A client that loads Agent Plugins gets the MCP
server and the four skills from a clone of the repo. The plugin starts the `pond` command, so install pond first.

pond is the one store for the memories and decisions of all your agent tools. Install also adds a short block to
`~/.codex/AGENTS.md`, `~/.gemini/GEMINI.md`, `~/.qwen/QWEN.md` and `~/.copilot/copilot-instructions.md`, for each
of these agents that is installed. `pond import-memories` saves the notes that these files hold as pond memories.

An agent records a decision with `post` (kind `decision`): the decision, the reason (`why`, required) and the
evidence links. pond adds your name, the agent tool and the session. `decisions` shows each record as
"Ana decided on 2026-12-15: Do not add a retry queue. Why: … Evidence: …". When a record of another person
conflicts with your task, the agent tells you who decided what and why, and offers to ask that person.

Install adds the MCP server to these agents: Claude Code, Codex, Cursor, Gemini CLI, Qwen Code, Grok Build, GitHub
Copilot CLI, VS Code, Hermes Agent and Muse Code. It skips an agent that is not installed. pond indexes the
sessions of Claude Code, Codex, Qwen Code, Gemini CLI and GitHub Copilot CLI. The memory block and the hooks are
for Claude Code only. Another MCP client can run `pond mcp`.

pond was named pensieve before. If the old install is on your Mac, `pond install` stops the old daemon and
moves `~/.pensieve` to `~/.pond`. It does not copy or delete data. It replaces the old MCP server, skills, memory
block and prompt hook. A `~/.pensieve` link and a `pensieve` command link stay until the next release.
`pensieve://` links and `PENSIEVE_*` variables still work.

To build from source, use Rust and the Swift command-line tools:

```bash
cargo build --release
sh mac/build.sh
target/release/pond install
```

## Memory

pond indexes the Claude Code memory files in `~/.claude/projects/*/memory` and writes them through `remember`.
Agents find memories with the `memory` tool when a memory applies, not at the start of each session. Each memory
links to the sessions that read or changed it. `record_state` keeps the next step and the blocker of each piece of
work.

The prompt hook adds memories to a prompt only when their score is above a measured floor. It starts in shadow
mode: it logs what it would show and shows nothing. `pond status` shows its mode.

## Query stats

The daemon counts the queries of the last day, week and month, with the tokens and time that they saved and spent.
`curl -s http://127.0.0.1:8790/stats` shows them. The saving is an estimate from a model of grep hunts in agent
transcripts.

## Thoughts

A thought is one piece of work that pond joins across your agent sessions, with its pull requests, tickets and
files. Ask your agent "where did I leave off?", or use the terminal:

```bash
pond thoughts            # a numbered list of your work
pond open 2              # continue thought 2 in a new tab
pond open 2 --new        # start a new session that reads thought 2
pond recall 2            # print the full context of thought 2
pond watch               # a list of the newest thoughts that refreshes itself
```

pond records where each session ran: the terminal app, its pane and the entry point of the agent. The hooks and
the MCP bridge send this, and the transcript gives the entry point. `pond open` opens a tab in the app of your
terminal. `pond open --there` uses the app where the session ran. If the session still runs, `pond open` shows
its pane and starts no new session. pond opens tabs in Terminal, iTerm, Ghostty (1.4 or later), Rex, Orca and
tmux. It can show a pane in Ghostty, Rex and tmux.

Each thought has a `pond://thought/th_…` link. Paste the link into an agent session to continue that work.

## Search

```bash
pond search "retry logic for webhooks" --kind code
```

Agents use the same search through MCP.

pond indexes a folder on its own when you work there often: 3 or more agent sessions on 2 or more days in the last
14 days. It tells your agent once, and the menu bar item lists the folder with "Stop indexing". To stop, tell your
agent, which calls `index_folder` with `decline` true. pond then removes the folder and adds it to the setting
`index_declined`. With the setting `index_auto` off, your agent asks you before pond indexes a folder.

## Export

pond makes and keeps everything on your Mac: sessions, memories and artifacts. `pond export` is the one way to
read all of it as a file. It writes JSONL to a file or to stdout. It sends nothing on the network.

```bash
pond export --out pond.jsonl [--since 2026-12-01T00:00:00Z]
```

The export holds everything. It has no filter. Each line holds the full text, absolute paths and the ids of your
sessions. The file stays on your Mac. You, or a sync client that you install, decide what to send. File contents
and file vectors never go into an export.

Each line is one JSON object. This is version 1 of the format:

- The header: `{"type":"header","pond_export":1,"app":"0.22.0","home":"/Users/me","since":null}`.
- One `"type":"thought"` line for each thought, before the session lines: `id`, `name`, `started`, `updated` and
  `parts`. A part is `{"session","a","z"}`: the exchanges `a` to `z` of one session.
- One `"type":"session"` line for each exchange (a prompt and its reply): `id` (`<session id>#<k>`), `session`,
  `text`, `embedding` (768 numbers or `null`), `created_at` (RFC 3339 or `null`), `rels`, `prs` and `tickets`.
- One `"type":"memory"` line for each memory chunk, with the same fields. Its `session` is `null`.
- One `"type":"artifact"` line for the live version of each artifact: `id`, `title`, `version`, `html`,
  `created_at`, `updated_at`, `session` and `rels`.
- One `"type":"skill"` line for each of your own skills: `id`, `name`, `description`, `updated_at`, `files`
  (`{"path","text"}` for `SKILL.md` and the text files beside it) and `rels`. Your own skills are the folders
  with a `SKILL.md` file in `~/.claude/skills` and `~/.agents/skills`. Skills that a plugin installed do not go out.

`rels` is a list of `{"repo","path"}`: the working folder and each file that an exchange touched. `repo` is the
git remote (`github.com/me/app`) or `null`. `prs` and `tickets` are the pull requests and tickets that the text
names. `--since` leaves out the records with a time before it. A record with no time always goes out.

`pond cloud <args...>` runs the separate `pond-cloud` add-on with the same arguments. pond finds it through
`POND_CLOUD_BIN`, then on your `PATH`. The add-on is not part of pond. Without it, `pond cloud` prints a message
and sends nothing.

## Artifacts

An artifact is one static HTML page with versions. Agents publish artifacts with the `publish_artifact` tool, and
the daemon serves each one at `http://127.0.0.1:8790/a/<id>`. The tools `artifacts`, `read_artifact` and
`delete_artifact` list, read and remove them.

```bash
pond publish report.html --title "Latency report"   # a new artifact
pond artifacts                                      # the list, newest first, with the URLs
pond publish report.html --id <id>                  # a new version of an artifact
```

pond keeps artifacts in `~/.pond/artifacts/<id>/`: `meta.json` and one `v<n>.html` for each version. Versions
never change. A title has 1 to 200 characters, and a page has at most 2 MiB.

## Settings

The menu bar item opens the settings window: General, Sources, File Types and Privacy. pond reads images, video
and audio by content only for the files that you use.

## Design

- [`GOALS.md`](GOALS.md): the scope and the principles.
- [`BASELINE.md`](BASELINE.md): the measurements of 0.21, which this version must beat.

## License

MIT
