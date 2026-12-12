# pond

<!-- mcp-name: io.github.TedHaley/pondwiki -->

[![Release](https://img.shields.io/github/v/release/TedHaley/pondwiki)](https://github.com/TedHaley/pondwiki/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform: macOS](https://img.shields.io/badge/platform-macOS%20%28Apple%20Silicon%29-lightgrey.svg)](https://pensieve.tools)

pond makes your coding agents faster and makes them use fewer tokens, and it keeps your work together across
agent sessions as thoughts.

It has four parts:

- **A background indexer.** It indexes your code, documents and agent sessions on your Mac. It runs at background
  priority and starts work only on file events.
- **An MCP server** for your agents: search (`search`, `read`, `similar`, `repo`), work across sessions (`thoughts`,
  `recall`, `name_thought`, `decisions`) and memory (`remember`, `forget`, `memory`, `record_state`).
- **Three skills.** `pond-search` tells agents when a search is better than grep. `pond-thoughts` tells them
  how to show your thoughts. `pond-memory` tells them how to save and find memories.
- **A menu bar item** that shows the status, the query stats and the settings.

Everything stays on your Mac. pond has one model, EmbeddingGemma, for the embeddings. It has no text model.

The command and the MCP server have the name `pond`.

## Install

pond needs a Mac with Apple silicon and macOS 14 or later.

```bash
curl -fsSL https://pensieve.tools/install.sh | sh
```

`pond install` adds the `pond` command link, a LaunchAgent, the MCP server for Claude Code and Codex, the skills, the memory block in
`~/.claude/CLAUDE.md` and the prompt hook in shadow mode. `pond uninstall --purge` removes all of them and the
index.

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

The menu shows the queries of the last day, week and month, with the tokens and time that they saved and spent. The
saving is an estimate from a model of grep hunts in agent transcripts.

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

Each thought has a `pond://thought/th_…` link. Paste the link into an agent session to continue that work.

## Search

```bash
pond search "retry logic for webhooks" --kind code
```

Agents use the same search through MCP.

## Export

`pond export` writes your session and memory chunks, with their vectors, as JSONL. It only writes a file or stdout.
It sends nothing on the network. File contents and file vectors never go into an export.

```bash
pond share init          # write a sample rules file to ~/.pond/share-rules.md
pond share status        # for each repo: what exports and what stays local
pond export --out chunks.jsonl [--since 2026-12-01T00:00:00Z]
```

The export is private first. A record names no project, so a team store keeps it for you only, until you share it
there. The rules file lists what never goes out:

- The `## never upload` section lists git remotes (`github.com/me/app`, `*` in the owner or the name) and folder
  globs (`~/scratch/**`). A session or memory that relates to one of them stays local, also when it relates to
  other repos.
- A subject in the `## blocked` section (`- ticket: ABC-123`) stays local.

A `## project: <slug>` section is optional. With `share: yes`, the work on its repos goes out with that project.
With `share: no`, it never goes out. These rules apply to projects:

- A record goes out with a project only when each of its repos is in a `share: yes` project. If the repos are in
  two projects, it goes to the first of them in the file.
- A ticket key is a subject only when it starts with a prefix on the `tickets:` line of its project
  (`tickets: PW-, POND-`). A record with no project sends no ticket subjects.

A session chunk relates to the repo of its working folder and to the repos of the files that it touched. A memory
relates to the repo of its folder. Each record names its subjects (repo, session, pull request, ticket), so that you
can remove all records of one subject later. Session ids go out only as a hash with a salt. The salt is in
`~/.pond/cloud-salt` and never goes out.

## Settings

The menu bar item opens the settings window: General, Sources, File Types and Privacy. pond reads images, video
and audio by content only for the files that you use.

## Design

- [`GOALS.md`](GOALS.md): the scope and the principles.
- [`BASELINE.md`](BASELINE.md): the measurements of 0.21, which this version must beat.

## License

MIT
