from pages_a import page, pre, table


def tools(rows):
    return table(["Tool", "Arguments", "Returns"], [[f"<code>{n}</code>", a, r] for n, a, r in rows])


SEARCH = [
    ("search", "<code>query</code>, <code>limit</code> = 8, <code>kind</code>",
     "One line per hit, best first: <code>path:line</code>, the enclosing definition, the line that matched, and an id "
     "for <code>read</code>, <code>similar</code> and <code>recall</code>. Query syntax: <code>\"exact\"</code>, "
     "<code>-word</code>, <code>ext:py</code>, <code>in:&lt;path&gt;</code>, <code>by:&lt;person&gt;</code>, "
     "<code>person:&lt;name&gt;</code>, <code>kind:code|doc|session|folder|repo|person</code>, <code>since:</code> and "
     "<code>until:</code> (<code>2026-10-01</code>, <code>3d</code>, <code>2w</code>, <code>yesterday</code>), "
     "<code>project:&lt;name&gt;</code> (sessions of that project)."),
    ("read", "<code>id</code> (one id, or several ids separated by spaces), <code>max_chars</code> = 12000, <code>ref</code>",
     "The full text of a result: code with its owners and recent commits, a document, or a session. Several ids share "
     "<code>max_chars</code>. With <code>max_chars</code>, a code hit continues into the code after it in its file. "
     "With <code>ref</code> (a git ref such as <code>origin/main</code>), pond reads the same definition as it is at "
     "that ref."),
    ("similar", "<code>id</code>, <code>limit</code> = 8",
     "The items most similar in meaning to a result, for example other code that does the same thing."),
    ("list_repos", "none", "The indexed git repos in the scope, with their size and the number of agent sessions in each."),
    ("repo", "<code>repo</code> (default: the repo that the agent is in), <code>part</code> = <code>overview</code> | "
     "<code>gaps</code> | <code>unexplored</code>, <code>inactive_days</code> = 180",
     "<code>overview</code>: where things are. That is the size, the languages, the top folders, the start of the "
     "README, the dependencies, the largest files, and the topics with their files and authors. <code>gaps</code>: the "
     "areas that people with no commits in <code>inactive_days</code> wrote most of, who knows each one best now, and "
     "its bus factor. <code>unexplored</code>: the areas next to your own work that your agent sessions did not touch, "
     "and who owns them."),
]

WORK = [
    ("thoughts", "<code>query</code>, <code>limit</code> = 8",
     "JSON, one card for each thought: its name, your words at its start (<code>asked</code>) and at its end "
     "(<code>left_off</code>), how the last reply ended, the session titles, the pull requests, tickets and files, a "
     "command that resumes the newest session (<code>resume</code>), a command that starts a new session on the "
     "thought (<code>start</code>), and two links (<code>link</code>, <code>session_link</code>). <code>query</code>: "
     "words that describe the work, a thought id or a <code>pond://</code> link. With no query, the newest "
     "thoughts come first."),
    ("recall", "<code>thought</code>",
     "The context of one thought: the part of each session in time order, with your prompts, the files, and where the "
     "last reply ended. <code>thought</code>: a thought id (<code>th_…</code>), a <code>pond://thought/</code> or "
     "<code>pond://session/</code> link, a session id from <code>search</code>, or words that describe the work. A "
     "session id of a Claude memory file gives the text of that file. A link to one exchange, "
     "<code>pond://session/&lt;id&gt;#&lt;k&gt;</code>, gives that prompt and its reply in full, the prompts "
     "before and after it, and a command that resumes the session."),
    ("name_thought", "<code>id</code>, <code>name</code>",
     "Saves a name for a thought. The name stays when pond builds the thoughts again. An empty name gives back the "
     "automatic name."),
    ("decisions", "<code>query</code>, <code>limit</code> = 8, <code>since</code>, <code>project</code>, "
     "<code>exclude_session</code>",
     "Earlier decisions about a topic from your other agent sessions and Claude memory files, newest first, grouped by "
     "thought. Each row has the date, a link to the exchange that matched (<code>pond://session/&lt;id&gt;#&lt;k&gt;</code>), "
     "what you asked and the part of the reply about the topic. “No earlier decisions” means that no session or memory file is about the topic. The "
     "session that calls the tool is left out. The decision records about the topic come first: those of other people, "
     "then your own from other sessions. Each record names the person, the date, the decision, the reason and the "
     "evidence links. The answer ends with what the agent does when a record conflicts with the task."),
]

MEMORY = [
    ("remember", "<code>name</code>, <code>description</code>, <code>type</code> = <code>user</code> | "
     "<code>feedback</code> | <code>project</code> | <code>reference</code>, <code>body</code>; to update: "
     "<code>id</code>, <code>expect_sha</code>; also <code>force_new</code>, <code>scope</code> = <code>project</code> | "
     "<code>global</code>, <code>project</code>, <code>section</code>, <code>session</code>",
     "Writes a Claude Code memory file in the memory folder of the repo, and its line in <code>MEMORY.md</code>. If a "
     "similar memory exists, it tells the agent to update that one. <code>force_new</code> saves a new memory anyway. "
     "<code>scope=global</code> saves a rule for every repo."),
    ("forget", "<code>id</code>, <code>reason</code>, <code>expect_sha</code>, <code>session</code>",
     "Moves a wrong or obsolete memory file to the trash, and removes its line from <code>MEMORY.md</code>. pond "
     "keeps the text, so <code>pond memory restore</code> can write it back."),
    ("memory", "<code>query</code> or <code>id</code>; also <code>project</code>, <code>scope</code> = <code>all</code> | "
     "<code>project</code>, <code>type</code>, <code>limit</code> = 5, <code>history</code>, <code>session</code>",
     "With <code>query</code>: the memories that rank for the topic, one line each, and the start of the best one. With "
     "<code>id</code>: one memory in full, with its sha, the sessions that wrote and edited it, its PRs, tickets, files, "
     "versions and links. <code>history=true</code> adds the earlier texts. With neither: the memories of this repo and "
     "of your home folder, newest first, and the open work of this repo."),
    ("record_state", "<code>status</code> = <code>active</code> | <code>waiting</code> | <code>blocked</code> | "
     "<code>done</code> | <code>dropped</code>, <code>next</code>, <code>blocked</code>, <code>waiting_on</code>, "
     "<code>thought</code>, <code>session</code>",
     "Records what the evidence of the work cannot show: the next step, a blocker, or who the work waits on. pond "
     "shows this line with its date after the evidence of the thought, and marks it when newer work exists."),
    ("todo", "<code>action</code> = <code>list</code> | <code>add</code> | <code>done</code> | <code>drop</code>; for add "
     "<code>text</code>, <code>due</code>, <code>thought</code>; for done or drop <code>id</code>, <code>reason</code>; "
     "for list <code>all</code>; also <code>session</code>",
     "The todo queue across sessions. <code>add</code> stores one item with the session and thought of the caller, "
     "and returns its id, for example <code>t12</code>. <code>list</code> gives the open items, due ones first, each "
     "with its <code>pond://</code> links. <code>done</code> and <code>drop</code> close one item."),
]

SESSIONS = [
    ("post", "<code>text</code>, <code>kind</code> = <code>note</code> | <code>decision</code> | <code>question</code> | "
     "<code>state</code>; also <code>files</code>, <code>reply_to</code>, <code>session</code>; for a decision "
     "<code>why</code>, <code>evidence</code>, <code>rejected</code>",
     "Sends one line of at most 600 characters to the other agent sessions in the repo of the caller. They get it "
     "with their next prompt, with their next file edit, or with <code>inbox</code>. Returns the id of the message, "
     "for example <code>m12</code>. The kind <code>decision</code> also stores a decision record, and it needs "
     "<code>why</code>: pond refuses a decision with no reason. <code>evidence</code> is a list of links, and "
     "<code>rejected</code> is the option that lost."),
    ("inbox", "<code>all</code> = false, <code>limit</code> = 20, <code>session</code>",
     "The messages and the turn results of other sessions that this session did not get yet, oldest first, and then "
     "the list of the other active sessions in the repo. <code>all=true</code> also gives the messages that the session got before."),
]

ARTIFACTS = [
    ("publish_artifact", "<code>html</code>, <code>title</code>; also <code>id</code>, <code>base_version</code>, <code>session</code>",
     "Publishes one HTML page of at most 2 MiB. With no <code>id</code>, it makes a new artifact with version 1. With "
     "<code>id</code>, it adds a version, and <code>base_version</code> must be the live version. If it is not, the "
     "error names the live version. Returns <code>id</code>, <code>version</code> and the local <code>url</code>."),
    ("artifacts", "<code>query</code>",
     "The artifacts, newest first: the id, the title, the live version, the time of the last change and the local "
     "URL. <code>query</code> keeps the titles that contain it."),
    ("read_artifact", "<code>id</code>, <code>version</code> = the live version",
     "The meta of one artifact (title, live version, times, session and folder) and the HTML of one version."),
    ("delete_artifact", "<code>id</code>",
     "Removes one artifact and all its versions from your Mac."),
]

page("mcp-tools", "MCP tools",
     "pond MCP tools reference: search, thoughts, decisions, memory, sessions and artifacts",
     "Reference for the 20 tools of the pond MCP server: search, read, similar, list_repos, repo, thoughts, "
     "recall, name_thought, decisions, remember, forget, memory, record_state, todo, post, inbox, publish_artifact, "
     "artifacts, read_artifact and delete_artifact, with their arguments.",
     "MCP tools reference",
     "This page lists the 20 tools of the pond MCP server, their arguments and what they return.",
     f"""
<p>Every connection gets all 20 tools. Each tool obeys the <a href="/docs/agents/#scope">scope</a> of the
connection, but the artifact tools do not use it. A default value follows <code>=</code>.</p>
{table(["Group", "Tools"], [
    ["Search", "<code>search</code>, <code>read</code>, <code>similar</code>, <code>list_repos</code>, <code>repo</code>"],
    ["Work across sessions", "<code>thoughts</code>, <code>recall</code>, <code>name_thought</code>, <code>decisions</code>"],
    ["Memory", "<code>remember</code>, <code>forget</code>, <code>memory</code>, <code>record_state</code>, <code>todo</code>"],
    ["Parallel sessions", "<code>post</code>, <code>inbox</code>"],
    ["Artifacts", "<code>publish_artifact</code>, <code>artifacts</code>, <code>read_artifact</code>, <code>delete_artifact</code>"],
])}

<h2 id="search">Search tools</h2>
{tools(SEARCH)}

<h3 id="search-output">What a search returns</h3>
<p>The result is short, because the agent reads it again on every later turn. One hit looks like this:</p>
{pre('src/billing/retry.rs:42  fn schedule_retry ▸ if decline.hard { return None; }  [code:1832]')}
<p>pond adds a note to some hits:</p>
<ul>
  <li><strong>(edited since indexed):</strong> the file changed after pond indexed it.</li>
  <li><strong>(main checkout; differs in your worktree):</strong> the agent works in a linked worktree, and its copy of the file is different.</li>
</ul>
<p>To see what an agent gets, run the same search in a terminal in the repo:</p>
{pre('pond search "retry failed webhook delivery" --kind code')}

<h2 id="work">Tools for work across sessions</h2>
<p>See <a href="/docs/thoughts/">Thoughts</a> for how pond builds thoughts.</p>
{tools(WORK)}

<h2 id="memory">Memory tools</h2>
<p>A memory id has the form <code>claude:memory/&lt;folder&gt;/&lt;stem&gt;</code>. You can also give the path of
the memory file. See <a href="/docs/memory/">Memory</a>.</p>
{tools(MEMORY)}

<h2 id="sessions">Tools for parallel sessions</h2>
<p>In Claude Code, hooks give a session the work of the other sessions with no tool call. These tools are for a
message that an agent chooses to send, and for agents with no hooks. See
<a href="/docs/sessions/">Parallel sessions</a>.</p>
{tools(SESSIONS)}

<h2 id="artifacts">Artifact tools</h2>
<p>An artifact is one static HTML page with versions. Its id is a UUID. The daemon serves it at
<code>http://127.0.0.1:8790/a/&lt;id&gt;</code>. See <a href="/docs/share/#artifacts">Artifacts</a>.</p>
{tools(ARTIFACTS)}

<h2 id="errors">Errors and the log</h2>
<p>A bad argument, an unknown id or an item outside the scope comes back to the agent as a readable error. pond
logs each call on your Mac. The <a href="/docs/#query-stats">query stats</a> in the menu come from this log.</p>
""")

page("thoughts", "Thoughts",
     "Thoughts: your work joined across agent sessions | pond",
     "A pond thought joins one piece of work across your agent sessions, with its pull requests, "
     "tickets and files. Continue it with a pond://thought link or the pond command.",
     "Thoughts",
     "This page tells you what a thought is, how pond builds it, and how you and your agents use it.",
     f"""
<h2 id="what-a-thought-is">What a thought is</h2>
<p>A thought is one piece of work that pond joins across your agent sessions. It holds the pull requests,
tickets and files that the sessions name. One session can hold parts of several thoughts. One thought can hold
parts of many sessions.</p>
<p>pond builds thoughts from the sessions that it indexes: Claude Code, Codex, Qwen Code, Gemini CLI and GitHub
Copilot CLI. After it indexes new session text, it builds the thoughts again.</p>

<h2 id="how">How pond builds thoughts</h2>
<ol>
  <li>Each exchange gets one vector. An exchange is one prompt, the reply of the agent and the files that it touched.</li>
  <li>pond cuts each session into parts. Each part is a run of exchanges about one topic.</li>
  <li>pond joins the parts that are about the same work. Meaning, shared files, and a pull request or ticket that both parts name make a join more likely. Another project, another branch and a long time between them make it less likely.</li>
</ol>
<p>Meaning alone thus joins only work that is near in time. Shared evidence joins work at any distance in time.</p>
<p>A thought takes the title of its main session, when the thought is the main work of that session. If not, it
takes the start of your first full prompt. A name from you or from an agent always wins.</p>

<h2 id="card">What a thought shows</h2>
{table(["Field", "What it is"], [
    ["Name", "The name of the work."],
    ["Asked", "Your own words at the start of the work."],
    ["Left off", "Your own words at the end of the work."],
    ["Ended", "How the last reply ended."],
    ["PRs, tickets, files", "The pull requests, tickets and files that the sessions name."],
    ["State", 'The next step, the blocker or who the work waits on, from <code>record_state</code> (see <a href="/docs/memory/#record-state">Record state</a>).'],
    ["Link", "<code>pond://thought/th_…</code>: paste it into an agent session to continue the thought."],
    ["Session link", "<code>pond://session/…</code>: the newest session of the thought."],
])}

<h2 id="cli">Thoughts from the terminal</h2>
{pre('''pond thoughts            # a numbered list of your work
pond thoughts webhooks   # the thoughts that match these words
pond open 2              # continue thought 2 in a new tab
pond open 2 --new        # start a new session that reads thought 2
pond open 2 --print      # only print the command
pond recall 2            # print the full context of thought 2
pond name 2 "retry logic for webhooks"
pond watch               # the newest thoughts, refreshed every 15 s''')}
<ul>
  <li>A thought can be a number of the last list, an id (<code>th_…</code>), a <code>pond://</code> link, or words that describe the work. <code>name</code> takes a number or an id.</li>
  <li><code>open</code> resumes the newest session of the thought. It opens a new tab in Terminal, iTerm, Orca or tmux. In another terminal app, it prints the command.</li>
  <li><code>open</code> works only for thoughts with Claude Code or Codex sessions.</li>
  <li><code>thoughts --json</code> prints the cards as JSON.</li>
</ul>
<p>In <code>watch</code>, use these keys:</p>
{table(["Key", "What it does"], [
    ["Click, or <kbd>1</kbd> to <kbd>9</kbd>", "Resumes the thought in a new tab."],
    ["<kbd>f</kbd>, or click [fork]", "Starts a new session that reads the thought."],
    ["<kbd>c</kbd>, or click [link]", "Copies the thought link."],
    ["<kbd>s</kbd>, or click [session]", "Copies the session link."],
    ["<kbd>r</kbd>", "Refreshes the list."],
    ["<kbd>q</kbd>", "Quits."],
])}

<h2 id="agents">Thoughts for your agents</h2>
<p>Ask your agent “what did I work on this week?” or “where did I leave off on the webhook retries?”. The agent
calls <code>thoughts</code> and shows the cards as the <code>pond-thoughts</code> skill tells it. When you paste
a <code>pond://</code> link, the agent calls <code>recall</code> and continues that work. When you give a thought
a name, the agent calls <code>name_thought</code>. See the <a href="/docs/mcp-tools/#work">MCP tools</a>.</p>
""")

page("memory", "Memory",
     "pond memory: Claude Code memory files, saved and found over MCP",
     "pond indexes the Claude Code memory files, writes them with remember, finds them with memory, and keeps "
     "every version. The prompt hook, auto memory and record_state.",
     "Memory",
     "This page tells you how pond saves, finds and forgets the memories of your agents.",
     f"""
<h2 id="files">Where memories are</h2>
<p>pond keeps memories as Claude Code memory files, in <code>~/.claude/projects/*/memory</code>. These are the
folders of Claude Code auto memory. Each folder has a <code>MEMORY.md</code> file with one line for each memory.</p>
<p>pond indexes these files. It keeps each version of each file. Each memory links to the sessions that read or
changed it, and to its pull requests, tickets and files.</p>
<p>Agents find memories when a memory applies, not at the start of each session.</p>

<h2 id="remember">Save a memory</h2>
<p>Agents save a memory with <code>remember</code>. The <code>pond-memory</code> skill and the memory block in
<code>~/.claude/CLAUDE.md</code> tell them when:</p>
<ul>
  <li>The user corrects the agent, or states a preference.</li>
  <li>The user confirms an approach or makes a decision.</li>
  <li>The user gives a project fact or a reference that the agent will need again.</li>
</ul>
<p>Agents do not save what the code or the git history shows, details of only one conversation, or secrets.</p>
{table(["Type", "What it holds"], [
    ["<code>user</code>", "A fact about the user. It goes in the memory folder of your home folder."],
    ["<code>feedback</code>", "A rule from a correction, with <strong>Why:</strong> and <strong>How to apply:</strong>."],
    ["<code>project</code>", "A fact about a repo."],
    ["<code>reference</code>", "A pointer to a document, a ticket or another source."],
])}
<ul>
  <li>pond writes the file and its line in <code>MEMORY.md</code>. Two writes to one folder never mix.</li>
  <li>If a similar memory exists, <code>remember</code> tells the agent to update that memory.</li>
  <li>To update a memory, the agent gives its id and the sha of the text that it read. If the file changed after the agent read it, pond refuses the write.</li>
  <li>Before its first write, pond copies every memory folder into one archive in <code>~/.pond</code>.</li>
</ul>

<h2 id="find">Find a memory</h2>
<p>Agents call <code>memory</code>:</p>
<ul>
  <li>With a topic: the memories that rank for the topic.</li>
  <li>With an id: one memory in full, with its sessions, versions and links.</li>
  <li>With no arguments: the memories of this repo and of your home folder, and the open work of this repo.</li>
</ul>
<p>Memories are saved notes and can be stale. The memory block and the <code>memory</code> tool tell agents to
check the state of a pull request or a ticket with <code>gh</code>.</p>

<h2 id="forget">Forget and restore</h2>
<p><code>forget</code> moves a memory file to <code>~/.pond/memory/trash</code>, and removes its line from
<code>MEMORY.md</code>. The agent must give a reason. pond keeps the text. To write the file back, run:</p>
{pre('''pond memory restore claude:memory/<folder>/<stem>
pond memory restore claude:memory/<folder>/<stem> --version 2   # an earlier version''')}

<h2 id="record-state">Record state</h2>
<p>When an agent stops or hands off work, it calls <code>record_state</code>. The state holds what the evidence
cannot show: the next step, a blocker, or who or what the work waits on. The status is <code>active</code>,
<code>waiting</code>, <code>blocked</code>, <code>done</code> or <code>dropped</code>. pond shows the state on
the <a href="/docs/thoughts/">thought</a>, with its date. It marks the state when newer work exists.</p>

<h2 id="todo">Todo queue</h2>
<p><code>todo</code> keeps the items to follow up on after a session stops: a download, an email or a review to
wait for. Each item keeps the session and the thought where an agent added it. A thought can have many items.
A later session calls <code>todo</code> with no arguments to get the queue. Then it opens the work of an item
with <code>recall</code> and its <code>pond://</code> link, and closes the item with <code>done</code> or
<code>drop</code>.</p>
<p>An item is due all day or at a time:</p>
<ul>
<li>A day only (<code>2027-01-05</code>, <code>tomorrow</code>, <code>3d</code>, <code>2w</code>) makes an all-day
item. It is due from the start of the day. Its notification comes at 09:00.</li>
<li>A time (<code>2027-01-05 14:00</code>, <code>tomorrow 9am</code>, <code>today 17:30</code>, <code>30m</code>,
<code>2h</code>) makes a timed item. It is due 15 minutes before the time, as a heads-up.</li>
</ul>
<p>When an item is due, pond tells you in two ways:</p>
<ul>
<li>The prompt hook puts a card of the due items before the next prompt of each session. Each line says "all day"
or the time, for example "today at 14:00, in 12 min". A session gets each item one time a day. The card goes out
in every hook mode, also <code>off</code>.</li>
<li>The menu bar app shows a macOS notification one time for each due item, for example "At 14:00 (in 15 min)" or
"Today (all day)". It checks every 5 minutes. A click on the notification opens the thought of the item with
<code>pond open</code>.</li>
</ul>

<h2 id="decisions">Earlier decisions</h2>
<p><code>decisions</code> finds earlier decisions about a topic in your other sessions and memory files. The MCP
server tells agents to call it before they recommend a design, a threshold, a rule or an approach. If an earlier
decision conflicts with the plan, the agent names it with its date and link, and asks you. You can run it in a
terminal:</p>
{pre('pond decisions "retry policy for webhooks" --since 2w')}

<h2 id="decision-records">Decision records</h2>
<p>An agent records a decision with <code>post</code> and the kind <code>decision</code>. A record has these
fields:</p>
<ul>
  <li>Who: your name, the agent tool and the session. pond adds them.</li>
  <li>What: the decision, in one sentence (<code>text</code>).</li>
  <li>Why: the reason (<code>why</code>). pond refuses a decision with no reason.</li>
  <li>Evidence: links to a session, a pull request, a ticket or a file with its line (<code>evidence</code>).</li>
  <li>Rejected: the option that lost (<code>rejected</code>). This field is optional.</li>
</ul>
<p>pond has no text model, so it cannot read a reason from text. The agent that makes the decision writes the
reason as a field. Your name comes from the setting <code>author</code>. When the setting is empty, pond takes
the git user name of the repo, and then the full name of your macOS account.</p>
<p>The records are in <code>store.db</code>. They stay after the 7 days of a message, and
<code>pond export</code> writes one <code>decision</code> line for each record.</p>
<p><code>decisions</code> shows each record as one block that an agent can repeat to you:</p>
{pre('- Ana decided on 2026-12-15: Do not add a retry queue. Why: The webhook sender retries already. Evidence: src/webhook.rs:88')}
<p>The records of other people come under their own heading, apart from your own records of other sessions. In
Claude Code, the prompt hook adds the card “Decisions that can apply” when a record of another person or
another session matches your prompt. Each record comes one time.</p>
<p>A record of another person is a note. It does not block your task. When a record conflicts with your task,
the agent continues, and its answer tells you who decided what and why, with the evidence. You can then ask that
person with a <code>question</code> message.</p>

<h2 id="other-agents">Memory for every agent</h2>
<p>pond is the one store for the memories and decisions of all your agent tools. <code>pond install</code> adds a
short block to the user instruction file of each installed agent that has one:
<code>~/.codex/AGENTS.md</code>, <code>~/.gemini/GEMINI.md</code>, <code>~/.qwen/QWEN.md</code> and
<code>~/.copilot/copilot-instructions.md</code>. The block tells the agent to call <code>decisions</code> before
a design choice and to save with <code>remember</code>. Install changes only the text between its marker lines,
and <code>pond uninstall</code> removes the block.</p>
<p>To save the notes that these agents already hold as pond memories, run:</p>
{pre('pond import-memories')}
<p>The command reads <code>~/.codex/AGENTS.md</code>, <code>~/.gemini/GEMINI.md</code> and
<code>~/.qwen/QWEN.md</code>. Each section becomes one memory that names its source file. The command never
changes these files, and a second run saves nothing again. <code>--dry-run</code> only lists the memories.</p>

<h2 id="prompt-hook">The prompt hook</h2>
<p>The prompt hook runs in Claude Code on each prompt. It finds memories that can apply to the prompt, and adds
them as cards. It adds a card only when its score is more than a measured floor. The setting
<code>memory_hook</code> in <code>~/.pond/settings.json</code> has three values:</p>
{table(["Value", "What the hook does"], [
    ["<code>off</code>", "Nothing."],
    ["<code>shadow</code>", "Finds the memories and logs them. It shows nothing. Install sets this value."],
    ["<code>on</code>", "Shows up to 2 cards (<code>memory_hook_cards</code>), but only with a floor measured for the model."],
])}
<ul>
  <li>No floor is measured yet. Thus the hook shows no cards, also with <code>on</code>. <code>pond status</code> shows the mode and the floor.</li>
  <li>The hook skips slash commands, prompts of subagents, and prompts with fewer than 4 words or 24 characters.</li>
  <li>The hook has a limit of 120 ms. If the daemon does not answer in time, the prompt continues with no card.</li>
  <li>The log keeps the length of the prompt, not its text.</li>
</ul>

<h2 id="auto-memory">Auto memory</h2>
<p>Claude Code auto memory writes the same memory files, and it loads <code>MEMORY.md</code> at the start of each
session. Install leaves auto memory on. <code>pond install --memory</code> sets <code>autoMemoryEnabled</code>
to false in <code>~/.claude/settings.json</code>, but only when all these checks pass:</p>
<ul>
  <li>The prompt hook is in Claude Code.</li>
  <li>The floor of the hook is measured for the model.</li>
  <li>The setting <code>memory_hook</code> is <code>on</code>.</li>
  <li>The daemon imported the memory files.</li>
</ul>
<p>If a check fails, auto memory stays on, and install names the check. No floor is measured yet, so auto memory
stays on for now. <code>pond uninstall</code> puts back the earlier value.</p>
""")

page("sessions", "Parallel sessions",
     "pond parallel sessions: agents in one repo see the work of the others",
     "When you run more than one agent session in a repo, pond tells each session what the others work on, which "
     "files they changed and what each turn did. It reads this from the session transcripts.",
     "Parallel sessions",
     "This page tells you how agent sessions that work in one repo at the same time stay coordinated.",
     f"""
<h2 id="what">What each session gets</h2>
<p>You can run more than one agent session in one repo. In Claude Code, pond adds three things to the context of
each session, with no action from the agent:</p>
{table(["Text", "When", "What it holds"], [
    ["Other sessions active in this repo", "With the first prompt, and again when the list changes",
     "One line for each other session: the agent, the branch, what it works on, and the files that it changed last."],
    ["Results of other sessions", "With the next prompt or the next file edit",
     "The start of the last answer of a turn that changed files, and those files. Each result comes one time."],
    ["A warning with a file edit", "When another active session changed the same file in the last 30 minutes",
     "Who changed the file, when, and what that session works on. The advice is to read the file again."],
])}
<p>An agent does not look for the other sessions by its own choice. A test with two sessions that had only the
skills showed this: neither session called a tool to find the other. Thus pond brings the text to the agent.</p>

<h2 id="source">Where the data comes from</h2>
<p>pond does not ask the agent to report its work. Claude Code writes a transcript of each session, and pond reads
the new lines of the transcripts of the sessions that are active:</p>
<ul>
  <li>The first prompt of a session is what it works on.</li>
  <li>Each file edit in the transcript is a changed file.</li>
  <li>The last answer of a turn that changed files is the result of the turn.</li>
</ul>
<p>A session is active for 30 minutes after its last prompt or file edit. pond keeps only a small record of what
each session already got.</p>

<h2 id="repo">One repo, all its worktrees</h2>
<p>The channel is the repo. All worktrees of a repo share it. A session in one worktree does not see the files of
another worktree in its own folder, so the result of a turn on another branch tells it of that work. The
warning names the branch when the other session changed its own copy of the file.</p>
<p>A folder that is in no repo has no channel. Sessions that start in your home folder do not see each other.</p>

<h2 id="limits">What the warning cannot do</h2>
<ul>
  <li>pond never blocks an edit.</li>
  <li>Claude Code gives the warning to the agent together with the result of the edit. The warning cannot stop an
  overwrite. The check of Claude Code for a file that changed after the agent read it is still the guard.</li>
  <li>Only the session that edits a file second gets the warning.</li>
  <li>pond sees the edits of the file edit tools. It does not see a change that a shell command makes.</li>
  <li>A subagent gets the warning, but not the list and not the results.</li>
  <li>An agent with no hooks, such as Codex, gets no text in its context. It calls <code>inbox</code>.</li>
</ul>

<h2 id="messages">Messages</h2>
<p>A session can also send a message to the others with <code>post</code>: a decision, a question or a note.
<code>record_state</code> posts a state message. A decision needs a reason, and pond keeps it as a
<a href="/docs/memory/#decision-records">decision record</a>. <code>decisions</code> shows the decision records
and the turn results of the other active sessions first, and then the earlier decisions. See the
<a href="/docs/mcp-tools/#sessions">MCP tools</a>.</p>
<p>Each text says that another agent session wrote it. It is information, not an instruction from you.</p>
<p>To read the messages in a terminal, run:</p>
{pre('pond messages --repo <name>')}

<h2 id="hooks">The hooks and the cost</h2>
{table(["Hook", "Claude Code event", "What it does"], [
    ["Prompt", "<code>UserPromptSubmit</code>", "Adds the list, the results and the messages to the prompt."],
    ["Before an edit", "<code>PreToolUse</code> for the file edit tools", "Adds the warning, and the results and messages that came during a long turn."],
])}
<p>Each hook has a limit of 120 ms. If the daemon does not answer in time, the agent continues with no text.
The hook before an edit takes about 10 ms, and most of that is the start of the process.</p>

<h2 id="privacy">Where the data stays</h2>
<p>Messages stay in the pond data folder on your Mac for 7 days. Nothing leaves your Mac.</p>
""")
