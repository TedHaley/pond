from pages_a import page, pre, table

page("benchmark", "Benchmark",
     "pond benchmark: MCP code search against grep for Claude Code agents",
     "How the Python app of pond (0.21 and earlier) was measured against grep with Claude Sonnet in Claude Code, "
     "and the first-index energy of 0.22 against 0.21. The method, the results and the limits.",
     "Benchmark",
     "This page tells you how we measured pond against grep, what the results are, and what we did not measure.",
     f"""
<div class="note warn"><p>The agent and search results on this page measured the Python app of pond (0.21
and earlier). pond 0.22 is a new app in Rust. The agent benchmark has not been run on 0.22 yet. Only the
<a href="#first-index">first-index numbers</a> measured 0.22.</p></div>

<div class="stats">
  <div><b>−47%</b><span>tool calls per lookup: 1.81 against 3.42</span></div>
  <div><b>−23%</b><span>cost per lookup: $0.039 against $0.051</span></div>
  <div><b>−29%</b><span>time per lookup: 6.8 s against 9.5 s</span></div>
  <div><b>90%</b><span>tasks solved, the same as with grep (129 / 144)</span></div>
</div>
<p>These four numbers are from the last batch (2026-10-13), with clean Claude Code settings. pond solved as many
tasks as grep, with about half the tool calls. An earlier batch, with pond 0.5.6, solved 91% against 85% with
grep. The later clean batches did not repeat this gain.</p>

<h2 id="method">Method</h2>
<ol>
  <li>A script made tasks from indexed code. Each task described one piece of code. The answer was the file that held it.</li>
  <li>It wrote each task in one of these styles: a plain description, a name that the code defines, an error string from the code, or a mix of a name and words.</li>
  <li>It split the tasks into a dev set, which we used to tune pond, and a test set, which we did not use to tune.</li>
  <li>It ran Claude Sonnet headless through Claude Code (<code>claude -p</code>) on each test task, once in each setup.</li>
  <li>It recorded whether the answer named the right file, the tool calls, the tokens, the time, and the cost that Claude Code reported.</li>
</ol>
{table(["Setup", "Tools that the agent had"], [
    ["grep", "Read, Grep and Glob"],
    ["guided", "Read, Grep and Glob, plus pond's <code>search</code>, <code>read</code> and <code>similar</code>, plus a “search before you grep” instructions block"],
    ["only", "pond's tools and Read, with no Grep or Glob. Only in the later batches."],
])}
{table(["Item", "Value"], [
    ["Model", "Claude Sonnet, in Claude Code"],
    ["Tasks", "72 held-out (test) tasks"],
    ["Repos", "4 repos, from 504 to 34,847 files"],
    ["Runs", "Each task twice in each setup: 144 runs per setup"],
    ["Order", "All setups of a batch ran interleaved, in one batch"],
])}
<p>Cost depends on the state of the prompt cache of Claude. The same tokens can cost 4 times more with a cold cache.
Thus we compare cost only between setups in one batch.</p>

<h2 id="results">Results: first batch (pond 0.5.6)</h2>
{table(["", "grep", "guided (pond)", "Change"], [
    ["Tasks solved", "123 / 144 (85%)", "<strong>131 / 144 (91%)</strong>", "+6 points"],
    ["Tool calls per lookup", "3.44", "<strong>1.97</strong>", "−43%"],
    ["Cost per lookup", "$0.050", "<strong>$0.041</strong>", "−18%"],
    ["Tokens per lookup", "67k", "<strong>57k</strong>", "−16%"],
    ["Time per lookup (mean)", "10.9 s", "<strong>8.6 s</strong>", "−21%"],
], num=(1, 2, 3))}

<h2 id="clean-runs">Results: later batches with clean settings</h2>
<p>The first batch loaded the Claude Code settings of the computer that ran it. The later batches loaded only the
settings of the repo (<code>--setting-sources project,local</code>). This is the last of them, run on 2026-10-13
with the same 72 tasks:</p>
{table(["Setup", "Solved", "Tool calls", "Cost per lookup", "Time (mean)"], [
    ["grep", "129 / 144", "3.42", "$0.051", "9.5 s"],
    ["guided", "129 / 144", "1.81", "$0.039", "6.8 s"],
    ["only", "130 / 144", "1.70", "$0.038", "6.5 s"],
], num=(1, 2, 3, 4))}
<ul>
  <li><strong>Accuracy was level with grep.</strong> This task set suits grep: most descriptions use words that are in the code.</li>
  <li><strong>Cost and time were lower.</strong> Guided was 23 to 25% cheaper and 25 to 29% faster than grep in the two clean batches.</li>
  <li><strong>6 tasks failed in every setup.</strong> Their description fits a near-copy of the answer as well as the answer.</li>
</ul>

<h2 id="search-only">Search alone, with no agent</h2>
<p>A second set measured one search, with no agent. It had 2,377 queries in the same four repos. Each query had one
right file. “@1” is the share of queries where the right file was first. The grep row is one case-insensitive grep,
with files ranked by the number of matches.</p>
{table(["Query kind", "Queries", "pond 0.6.4 @1", "grep @1"], [
    ["Question in plain words", "334", "47.9%", "0%"],
    ["Name plus words", "333", "70.9%", "0%"],
    ["Name", "219", "94.1%", "51.3%"],
    ["Exact string", "714", "84.6%", "85.2%"],
    ["String that 2 or more files contain", "404", "37.1%", "39.7%"],
    ["Message as it shows in a log", "373", "56.3%", "0%"],
    ["<strong>All</strong>", "2,377", "<strong>65.9%</strong>", "37.1%"],
], num=(1, 2, 3))}
<p>In the top 8 results, pond had the right file for 91.6% of queries. Grep had it for 53.1%. Grep was level
with pond on exact strings.</p>

<h2 id="overview-tool">Repo overviews</h2>
<p>We asked “Give me a high-level overview of this repository” in five repos, three times each. A second Claude run
checked each claim against the code. Only confirmed errors count.</p>
{table(["Setup", "Wrong claims (15 answers)", "Tool calls", "Cost", "Time (median)"], [
    ["grep, repo with no CLAUDE.md", "10", "4.1", "$0.056", "13.0 s"],
    ["Repo overview, repo with no CLAUDE.md", "<strong>4</strong>", "1.4", "$0.034", "12.0 s"],
    ["grep, repo with its CLAUDE.md", "3", "1.5", "$0.035", "10.0 s"],
    ["Repo overview, repo with its CLAUDE.md", "2", "1.2", "$0.044", "11.9 s"],
], num=(1, 2, 3, 4))}
<p>If a repo has good notes for the agent, grep needs no help. The overview helps most when a repo has no notes.
Today, <code>repo</code> with <code>part=overview</code> gives the overview.</p>

<h2 id="first-index">First index: 0.22 against 0.21</h2>
<p>Each version indexed the same repo (238 tracked files) into an empty data folder, on an Apple M4 Max on AC power.
Each number comes from one run.</p>
{table(["", "0.21", "0.22"], [
    ["Time to the full index", "115 s", "100 s"],
    ["CPU seconds", "64.1", "5.2"],
    ["Energy Impact, mean until the full index", "24.8", "3.8"],
    ["Peak memory", "4.1 GB", "2.3 GB"],
    ["Energy Impact when idle after the index", "9.4", "0.02"],
], num=(1, 2))}
<p>Energy Impact is the <code>POWER</code> column of <code>top</code>. It is a relative score, not watts. 0.22
embeds on the GPU, and CPU seconds do not include GPU time. These are thus not verified energy numbers.</p>

<h2 id="limits">What we did not measure</h2>
<ul>
  <li><strong>pond 0.22 with agents.</strong> The agent and search results above measured the Python app.</li>
  <li><strong>Other models and agents.</strong> Every agent run used Claude Sonnet in Claude Code. We did not measure Codex.</li>
  <li><strong>Other repos.</strong> The tasks came from four repos on one computer. We do not publish their names, and the run files are not public.</li>
  <li><strong>Full coding tasks.</strong> Each task asked the agent to find one file. We did not measure whether pond helps an agent fix a bug or ship a feature.</li>
  <li><strong>Generated tasks.</strong> A model wrote the tasks from the code. Real questions from real sessions are noisier.</li>
  <li><strong>Independent runs.</strong> Nobody outside the project has run the benchmark.</li>
</ul>
""")

EXPORT_HEADER = '{"type":"header","pond_export":1,"app":"0.22.0","home":"/Users/me","since":null}'

page("share", "Export and artifacts",
     "pond export and artifacts: all your records in one local file",
     "pond export writes all your sessions, memories and artifacts as JSONL to a file on your Mac. The file holds "
     "everything, and pond sends nothing. Artifacts are HTML pages that pond keeps and serves on your Mac.",
     "Export and artifacts",
     "This page tells you what an artifact is, what <code>pond export</code> writes, and what stays on your Mac.",
     f"""
<p>pond makes and keeps everything on your Mac: your sessions, your memories and your artifacts.
<code>pond export</code> is the one way to read all of it as a file. pond itself sends nothing on the network.</p>
<div class="note"><p>The export holds everything. It has no filter. Each line holds the full text, absolute paths
and the ids of your sessions. The file stays on your Mac. You, or a sync client that you install, decide what to
send.</p></div>

<h2 id="artifacts">Artifacts</h2>
<p>An artifact is one static HTML page with versions. An agent publishes it with the
<code>publish_artifact</code> tool, and you publish a file with <code>pond publish</code>. Versions start at 1 and
never change. A new version needs the number of the live version, so that one writer cannot replace the work of
another.</p>
{pre('''pond publish report.html --title "Latency report"
pond artifacts
pond publish report.html --id 3f0c2d0e-8a53-4b7e-9c1a-2f4d6b8a0c1e''')}
{table(["Item", "Value"], [
    ["Where", "<code>~/.pond/artifacts/&lt;id&gt;/</code>: <code>meta.json</code> and one <code>v&lt;n&gt;.html</code> for each version. Only you can read the files."],
    ["Id", "A UUID that pond makes."],
    ["Limits", "A title of 1 to 200 characters. An HTML page of at most 2 MiB."],
    ["URL", "<code>http://127.0.0.1:8790/a/&lt;id&gt;</code> is the live version. Add <code>?v=2</code> for version 2."],
])}
<p>The daemon serves the page to this Mac only. It sends the page in a sandbox: the scripts of the page run, but
they cannot call the daemon. See the <a href="/docs/mcp-tools/#artifacts">artifact tools</a>.</p>

<h2 id="export">The export</h2>
{pre('''pond export --out pond.jsonl
pond export --since 2026-12-01T00:00:00Z --out pond.jsonl''')}
<p>The export reads the index and the artifact store. It does not need the daemon. With no <code>--out</code>, it
writes to stdout. Only you can read a file that it writes. It prints the number of lines of each type.</p>
<p><code>--since</code> leaves out the sessions and memories with a time before it, and the artifacts that did
not change after it. A record with no time always goes out.</p>
<p>The export does not hold the contents of your files, or the vectors of your code and documents.</p>

<h2 id="record">The format, version 1</h2>
<p>Each line is one JSON object. The first line is the header:</p>
{pre(EXPORT_HEADER)}
<p>One line follows for each exchange of a session (<code>"type":"session"</code>), for each chunk of a memory
(<code>"type":"memory"</code>) and for each artifact (<code>"type":"artifact"</code>). An exchange is one prompt
and its reply.</p>
<p>Before the session lines, one line (<code>"type":"thought"</code>) gives each thought. A reader uses the parts
to find the thought of each exchange.</p>
<p>One line (<code>"type":"decision"</code>) gives each
<a href="/docs/memory/#decision-records">decision record</a>. It has the fields <code>id</code>,
<code>author</code>, <code>client</code>, <code>session</code>, <code>branch</code>, <code>what</code>,
<code>why</code>, <code>evidence</code> (a list of links), <code>rejected</code>, <code>created_at</code>,
<code>rels</code>, <code>prs</code> and <code>tickets</code>.</p>
{table(["Field of a thought line", "Value"], [
    ["<code>id</code>, <code>name</code>", "The id of the thought, and the name that you gave it or that pond made."],
    ["<code>started</code>, <code>updated</code>", "The times of its first and of its last exchange (RFC 3339, UTC), or <code>null</code>."],
    ["<code>parts</code>", "A list of <code>{{\"session\", \"a\", \"z\"}}</code>: the exchanges <code>a</code> to <code>z</code> of one session. A thought has all its parts, also with <code>--since</code>."],
])}
{table(["Field of a session or memory line", "Value"], [
    ["<code>id</code>", "The session id and the number of the exchange (<code>&lt;session&gt;#&lt;k&gt;</code>), or the memory id and the number of the chunk."],
    ["<code>session</code>", "The session id. <code>null</code> for a memory."],
    ["<code>text</code>", "The prompt, an empty line and the reply, or the text of the memory chunk. The text is complete."],
    ["<code>embedding</code>", "The 768 numbers of its EmbeddingGemma vector, or <code>null</code>."],
    ["<code>created_at</code>", "The time of the exchange or of the memory (RFC 3339, UTC), or <code>null</code>."],
    ["<code>rels</code>", "A list of <code>{{\"repo\", \"path\"}}</code>: the working folder and each file that the exchange touched. <code>repo</code> is the git remote (<code>github.com/me/app</code>) or <code>null</code>. <code>path</code> is absolute."],
    ["<code>prs</code>", "The pull requests that the text names (<code>github.com/me/app/pull/12</code>), at most 20."],
    ["<code>tickets</code>", "The ticket keys that the text names (<code>ABC-1</code>), at most 20."],
])}
{table(["Field of an artifact line", "Value"], [
    ["<code>id</code>, <code>title</code>", "The id and the title of the artifact."],
    ["<code>version</code>, <code>html</code>", "The live version and its HTML."],
    ["<code>created_at</code>, <code>updated_at</code>", "The times of version 1 and of the live version."],
    ["<code>session</code>", "The session of the agent that published it, or <code>null</code>."],
    ["<code>rels</code>", "The working folder of the publisher, as for a session. An empty list when pond does not know the folder."],
])}
<p>The last lines (<code>"type":"skill"</code>) give your own skills: the folders with a <code>SKILL.md</code> file
in <code>~/.claude/skills</code> and <code>~/.agents/skills</code>. Skills that a plugin installed do not go
out.</p>
{table(["Field of a skill line", "Value"], [
    ["<code>id</code>, <code>name</code>, <code>description</code>", "The name of the folder, and the name and the description from the front matter of <code>SKILL.md</code>."],
    ["<code>updated_at</code>", "The newest change time of its files (RFC 3339, UTC)."],
    ["<code>files</code>", "A list of <code>{{\"path\", \"text\"}}</code>: <code>SKILL.md</code> first, then the text files beside it. At most 64 files of at most 256 KiB each. pond does not follow links in the folder."],
    ["<code>rels</code>", "The folder of the skill, as for a session."],
])}

<h2 id="cloud">The cloud add-on</h2>
<p><code>pond cloud &lt;args...&gt;</code> runs a separate program, <code>pond-cloud</code>, with the same
arguments. pond looks for it in <code>POND_CLOUD_BIN</code>, then on your <code>PATH</code>. The add-on is not
part of pond. It reads the export and decides what to send. Without the add-on, <code>pond cloud</code> prints a
message and sends nothing.</p>
""")

page("privacy", "Privacy and data",
     "pond privacy: a local index, and what goes over the network",
     "pond indexes and searches on your Mac. This page lists where pond keeps data, what it changes, and "
     "each time it uses the network: the app download and the model download.",
     "Privacy and data",
     "This page tells you where pond keeps your data, and each time that pond or your agent uses the network.",
     f"""
<h2 id="local">What stays on your Mac</h2>
<ul>
  <li>Indexing and search run on your Mac. The model runs on the GPU of your Mac.</li>
  <li>The daemon listens on <code>127.0.0.1</code> only, port 8790 by default. Other computers cannot connect to it.</li>
  <li>pond has no analytics and no account.</li>
  <li>pond never indexes files that look like secrets: keys, <code>.env</code> files, password exports and recovery codes. The Privacy tab of the settings window lists the patterns.</li>
  <li>pond does not write to your repos.</li>
</ul>

<h2 id="where">Where pond keeps data</h2>
{table(["Path", "What it holds"], [
    ["<code>~/.pond</code>", "The index, the settings (<code>settings.json</code>), the program, the log of MCP calls, the versions of your memory files, the memory trash, your artifacts (<code>artifacts</code>), and the backups of the files that install changed. <code>pond uninstall --purge</code> removes it."],
    ["<code>~/.cache/huggingface/hub</code>", "The model files."],
    ["<code>~/.claude/projects/*/memory</code>", 'The memory files that <code>remember</code> writes (see <a href="/docs/memory/">Memory</a>).'],
])}
<p>pond logs each MCP call: the tool, its arguments, the time and the size of the answer. The query stats come
from this log. For the prompt hook, the log keeps the length of the prompt, not its text.</p>
<p>Install also changes the config files of the agents that it sets up. See
<a href="/docs/install/#what-install-does">What install changes</a>.</p>

<h2 id="network">When pond uses the network</h2>
{table(["When", "What goes over the network", "To"], [
    ["You run the install script", "The download of <code>Pond.dmg</code>", "GitHub Releases"],
    ["The first start of the daemon", "The download of the config, the tokenizer and the text part of EmbeddingGemma 2", "Hugging Face (<code>huggingface.co</code>)"],
    ["The first image, video or audio file in use", "The download of the image part (about 340 MB) or the sound part (about 610 MB) of the model", "Hugging Face"],
])}
<p>If <code>HF_TOKEN</code> is set, or a Hugging Face token file exists, the model download sends that token.
pond makes no other network calls. It does not look for updates, and it does not call GitHub or your git
remotes.</p>
<p><code>pond export</code> writes all your sessions, memories and artifacts to a file on your Mac. The file holds
everything, with absolute paths and session ids. pond sends nothing. <code>pond cloud</code> only runs the
separate <code>pond-cloud</code> add-on, when you installed it. See
<a href="/docs/share/">Export and artifacts</a>.</p>

<h2 id="agents">Your agent</h2>
<p>pond is a tool that your agent calls. If you use a cloud agent, such as Claude Code or Codex, what the agent
reads from pond goes to its provider. This is the same as a file that the agent reads with grep. pond sends
nothing to the agent until the agent calls a tool.</p>
<p>The prompt hook is the exception. When it is on and a floor is measured, it adds memory cards to a prompt. In
shadow mode, which install sets, it adds nothing.</p>

<h2 id="site">This website</h2>
<p>pond.wiki counts page views with <a href="https://www.goatcounter.com/">GoatCounter</a>, which sets no
cookies. The app does not use it.</p>
""")

FAQ = [
    ("Is pond free?", "Yes. pond is free and open source under the MIT license. The code is on <a href=\"https://github.com/TedHaley/pond\">GitHub</a>. There is no account and no paid plan."),
    ("Which Macs can run pond?", "A Mac with Apple silicon and macOS 14 or later. See <a href=\"/docs/install/#requirements\">Requirements</a>."),
    ("Which agents can use it?", "<code>pond install</code> sets up Claude Code, Codex, Cursor, Gemini CLI, Qwen Code, Grok Build, GitHub Copilot CLI, VS Code, Hermes Agent and Muse Code. pond indexes the sessions of Claude Code, Codex, Qwen Code, Gemini CLI and GitHub Copilot CLI. Other MCP clients can connect manually over stdio or HTTP. See <a href=\"/docs/agents/\">Agents</a>."),
    ("Does anything leave my Mac?", "Your files, code and sessions do not leave because of pond. pond downloads the app and the model, and makes no other network calls. If your agent is a cloud agent, what it reads goes to its provider. See <a href=\"/docs/privacy/\">Privacy and data</a>."),
    ("Can I get my sessions and memories out of pond?", "Yes. <code>pond export</code> writes all your sessions, memories and artifacts to a JSONL file on your Mac. The file holds everything, with absolute paths and session ids, and pond sends nothing. You, or a sync client that you install, decide what to send. See <a href=\"/docs/share/\">Export and artifacts</a>."),
    ("Do I need an AI model or an API key?", "No. pond has one local model, EmbeddingGemma 2, for the search. It downloads the model at the first start. It has no text model."),
    ("Why does my terminal not find the pond command?", "Install links the command into <code>/opt/homebrew/bin</code>, <code>/usr/local/bin</code> or <code>~/.local/bin</code>, and it prints the folder. If the folder is <code>~/.local/bin</code> and it is not on your <code>PATH</code>, add <code>export PATH=\"$HOME/.local/bin:$PATH\"</code> to <code>~/.zshrc</code>. You can also type the full path <code>~/.pond/bin/pond</code>."),
    ("How do I make my agent use pond and not grep?", "<code>pond install</code> adds the MCP server and the <code>pond-search</code> skill. The MCP server also tells the agent to search before grep. Agents still use grep to list every use of a name that they already know."),
    ("Is it better than grep?", "In our benchmark of the Python app, it found the right file with about half the tool calls, at 18 to 25% lower cost. pond 0.22 is not measured yet. See the <a href=\"/docs/benchmark/\">benchmark</a> for the method and the limits."),
    ("Does pond replace Claude Code auto memory?", "Not yet. pond reads and writes the same memory files, and auto memory stays on. <code>pond install --memory</code> turns auto memory off only after the prompt hook has a measured floor. See <a href=\"/docs/memory/#auto-memory\">Auto memory</a>."),
    ("Why does the prompt hook show nothing?", "Install sets the hook to shadow mode. It finds memories and logs them, but it shows nothing. No floor is measured yet, so it shows no cards in <code>on</code> mode either. See <a href=\"/docs/memory/#prompt-hook\">The prompt hook</a>."),
    ("How do I see what pond indexes?", "Run <code>pond status</code>. It shows the number of repos, code chunks, files and sessions, and what pond indexes now. The menu bar item shows a short status."),
    ("Can I limit an agent to one repo?", "By default, the scope of an agent is the repo that it started in. See <a href=\"/docs/agents/#scope\">Scopes</a>."),
    ("How do I uninstall it?", "Run <code>pond uninstall</code>, or <code>pond uninstall --purge</code> to also remove the index. See <a href=\"/docs/install/#uninstall\">Uninstall</a>."),
    ("How do I report a bug?", "Open an issue on <a href=\"https://github.com/TedHaley/pond/issues/new/choose\">GitHub</a>."),
]

page("faq", "FAQ",
     "pond FAQ: Macs, privacy, agents, memory and grep",
     "Answers about pond: price, which Macs and agents it works with, privacy, the model, memory, the prompt "
     "hook, and how it compares with grep.",
     "Frequently asked questions",
     "This page answers the questions that people ask most about pond.",
     "".join(f'<h2 id="q{i}">{q}</h2><p>{a}</p>' for i, (q, a) in enumerate(FAQ, 1)),
     )
