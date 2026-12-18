from pages_a import page, pre, table

STDIO_JSON = '''{
  "mcpServers": {
    "pond": {
      "command": "/Users/you/.pond/bin/pond",
      "args": ["mcp"]
    }
  }
}'''

page("agents", "Agents",
     "pond for Claude Code, Codex, Cursor, Gemini CLI and other MCP clients",
     "What pond install adds to Claude Code, Codex, Cursor, Gemini CLI, Qwen Code, Grok Build, GitHub Copilot, "
     "Hermes Agent and Muse Code. How to connect other MCP clients over stdio or HTTP, and how scopes work.",
     "Agents",
     "This page tells you what install adds to each agent, which sessions pond indexes, and how to connect other MCP clients.",
     f"""
<p><code>pond install</code> sets up Claude Code, Codex and the agents in <a href="#more-agents">More agents</a>.
It skips an agent that is not installed. Restart each open session after install, because an agent loads its MCP
servers when it starts. You can connect other MCP clients manually.</p>

<h2 id="claude-code">Claude Code</h2>
{table(["Part", "Where", "What it does"], [
    ["MCP server", "<code>~/.claude.json</code>, through <code>claude mcp add --scope user</code>", "Gives Claude Code the 20 tools in every project. Claude Code shows them as <code>mcp__pond__search</code>, <code>mcp__pond__read</code> and more."],
    ["Skills", "<code>~/.agents/skills</code>, with a link in <code>~/.claude/skills</code>", "<code>pond-search</code>, <code>pond-thoughts</code>, <code>pond-memory</code> and <code>pond-messages</code>."],
    ["Memory block", "<code>~/.claude/CLAUDE.md</code>", "Tells Claude to call <code>memory</code> at the start of a task, to save with <code>remember</code>, and to call <code>record_state</code> when it stops."],
    ["Prompt hook", "<code>UserPromptSubmit</code> in <code>~/.claude/settings.json</code>", 'Finds memories that can apply to a prompt. It starts in shadow mode and shows nothing (see <a href="/docs/memory/#prompt-hook">The prompt hook</a>). It also adds the work of the other sessions in the repo.'],
    ["Edit hook", "<code>PreToolUse</code> in <code>~/.claude/settings.json</code>", 'Warns when another active session changed the same file (see <a href="/docs/sessions/">Parallel sessions</a>).'],
])}
<p>Install uses the <code>claude</code> command to add the MCP server. If the command is not found, install skips
the MCP server for Claude Code.</p>

<h2 id="codex">Codex</h2>
{table(["Part", "Where", "What it does"], [
    ["MCP server", "<code>~/.codex/config.toml</code>", "Gives Codex the 20 tools."],
    ["Skills", "<code>~/.agents/skills</code>, with a link in <code>~/.codex/skills</code>", "The same four skills."],
])}
<p>Install writes its entry between two marker lines. When uninstall removes the entry, the rest of the file stays
the same.</p>
{pre('''# pond:start
[mcp_servers.pond]
command = "/Users/you/.pond/bin/pond"
args = ["mcp"]
# pond:end''')}
<p>Codex has no memory block and no prompt hook. pond indexes your Codex sessions from <code>~/.codex</code>,
so <code>search</code>, <code>thoughts</code> and <code>decisions</code> also find earlier Codex work.</p>

<h2 id="more-agents">More agents</h2>
<p>For each agent in this table, install adds the MCP server to the config file of the agent in your home folder.
<code>pond uninstall</code> removes it, and <code>pond status</code> shows it.</p>
{table(["Agent", "Installed when this folder exists", "MCP server", "Sessions"], [
    ["Cursor", "<code>~/.cursor</code>", "<code>mcpServers</code> in <code>~/.cursor/mcp.json</code>", "Not indexed"],
    ["Gemini CLI", "<code>~/.gemini</code>", "<code>mcpServers</code> in <code>~/.gemini/settings.json</code>", "Indexed from <code>~/.gemini/tmp</code>"],
    ["Qwen Code", "<code>~/.qwen</code>", "<code>mcpServers</code> in <code>~/.qwen/settings.json</code>", "Indexed from <code>~/.qwen/projects</code>"],
    ["Grok Build", "<code>~/.grok</code>", "<code>[mcp_servers.pond]</code> in <code>~/.grok/config.toml</code>, between marker lines as for Codex", "Not indexed"],
    ["GitHub Copilot CLI", "<code>~/.copilot</code>", "<code>mcpServers</code> in <code>~/.copilot/mcp-config.json</code>, and a link to each skill in <code>~/.copilot/skills</code>", "Indexed from <code>~/.copilot/session-state</code>"],
    ["VS Code, for GitHub Copilot", "<code>~/Library/Application Support/Code/User</code>", "<code>servers</code> in <code>mcp.json</code> in that folder", "Not indexed"],
    ["Hermes Agent", "<code>~/.hermes</code>", "<code>mcp_servers</code> in <code>~/.hermes/config.yaml</code>", "Not indexed"],
    ["Muse Code", "<code>~/.config/muse</code>", "<code>mcp_servers</code> in <code>~/.config/muse/settings.json</code>, with the mode <code>optional</code>", "Not indexed"],
])}
<ul>
  <li>Before install changes one of these files, it keeps a copy in a folder for that agent in <code>~/.pond/backup</code>.</li>
  <li>Install changes only its own entry. The other servers, the other settings and the layout of the file stay the same.</li>
  <li>Install does not change a JSON file that has comments, or a layout that it cannot write back unchanged. It prints the entry to add by hand.</li>
  <li>Install does not change a server named <code>pond</code> that it did not add.</li>
  <li>These agents read skills from <code>~/.agents/skills</code>, where install puts the four skills: Cursor, Gemini CLI, Qwen Code, Grok Build and Muse Code.</li>
  <li>These agents get no memory block and no hooks. The prompt hook and the edit hook are for Claude Code only.</li>
  <li>pond does not index the sessions of Cursor, VS Code and Hermes Agent, because these agents keep them in a database and not in transcript files.</li>
  <li>pond does not index the sessions of Grok Build and Muse Code, because the format of their transcript lines is not documented.</li>
  <li>Install does not read <code>COPILOT_HOME</code>, <code>GROK_HOME</code>, <code>HERMES_HOME</code> or <code>XDG_CONFIG_HOME</code>. If you moved the config folder of an agent, add the server manually.</li>
</ul>
<div class="note"><p>The entries for Cursor, Gemini CLI, Qwen Code and VS Code were compared with config files that
these agents wrote. The entries for Grok Build, GitHub Copilot CLI, Hermes Agent and Muse Code, and the reader of
Copilot CLI sessions, follow the documentation of each agent. They are not yet tested with the agent
itself.</p></div>
<p>The Perplexity Mac app has no local MCP servers, and Cohere has no agent that runs on a Mac. Install adds
nothing for them.</p>

<h2 id="instructions">How agents know when to use pond</h2>
<ul>
  <li>The MCP server sends short instructions when an agent connects. They tell the agent to search before grep, to call <code>recall</code> for a <code>pond://</code> link, and to call <code>decisions</code> before it recommends a design.</li>
  <li>The description of each tool says when to call it.</li>
  <li>The four skills give the details. Agents that read <code>~/.agents/skills</code> also get them.</li>
</ul>

<h2 id="other-clients">Other MCP clients</h2>
<p>Install does not set up an MCP client that is not on this page. To connect one, add a stdio server that runs
<code>pond mcp</code>. Use the full path of the program, because a client can have a different
<code>PATH</code> than your terminal. Replace <code>/Users/you</code> with your home folder.</p>
{pre(STDIO_JSON)}
<p>The key and the file name are different for each client. Read the MCP documentation of your client.</p>
<ul>
  <li><code>pond mcp</code> connects to the daemon on port 8790. It does not start the daemon. The LaunchAgent that install adds keeps the daemon running.</li>
  <li>A client that speaks streamable HTTP can connect to <code>http://127.0.0.1:8790/mcp</code>.</li>
  <li>To use the skills, copy them from <code>~/.agents/skills</code> to the skills folder of your client, if it has one.</li>
</ul>

<h2 id="scope">Scopes</h2>
<p>Each MCP connection works in a scope: a part of the index. The tools return only items in the scope.</p>
<ul>
  <li><strong>auto</strong> is the default for <code>pond mcp</code>. It uses the folder that the agent started in. In an indexed repo, the scope is that repo. Outside a repo, the scope is everything.</li>
  <li>In a repo that pond does not index, <code>search</code> tells the agent to use grep for code. Agent sessions and memory files are still in the scope.</li>
  <li>An HTTP connection has no folder. With no <code>?scope=</code> in the URL, it gets everything.</li>
</ul>
{pre('''pond mcp --scope all                  # everything
pond mcp --scope repos/<repo path>    # one repo''')}
""")
