import AppKit

/// The daemon's HTTP routes on this Mac. A call waits for the answer.
enum Daemon {
    static let base: URL = {
        let env = ProcessInfo.processInfo.environment
        // PENSIEVE_*: the names before the rename, read for one release
        if let u = (env["POND_URL"] ?? env["PENSIEVE_URL"]).flatMap(URL.init(string:)) { return u }
        return URL(string: "http://127.0.0.1:\(env["POND_PORT"] ?? env["PENSIEVE_PORT"] ?? "8790")")!
    }()

    static func call(_ path: String, post body: [String: Any]? = nil) -> [String: Any]? {
        var r = URLRequest(url: base.appendingPathComponent(path))
        // A daemon that does not run refuses the connection at once. A daemon that runs answers /status from
        // memory, so 3 s is a hung daemon, not a busy one.
        r.timeoutInterval = 3
        if let body {
            r.httpMethod = "POST"
            r.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        var out: [String: Any]?
        let done = DispatchSemaphore(value: 0)
        URLSession.shared.dataTask(with: r) { data, _, _ in
            out = data.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]
            done.signal()
        }.resume()
        done.wait()
        return out
    }

    /// The answer of /status in one line. Before the daemon's first count, the counts are absent.
    static func statusLine(_ s: [String: Any]?) -> String {
        guard let s else { return "pond is not running" }
        if s["opening"] as? Bool == true { return "pond opens its index…" }
        if s["sessions"] == nil { return "Running · counting the index…" }
        let n = { (k: String) in (s[k] as? Int) ?? 0 }
        return "Running · \(n("sessions")) sessions · \(n("thoughts")) thoughts · \(n("repos")) repos"
    }

    /// What the daemon does now, from /status.
    static func stateLine(_ s: [String: Any]?) -> String {
        guard let s else { return "State: not running" }
        if s["opening"] as? Bool == true { return "State: opening the index" }
        if let d = s["downloading"] as? [String: Any], let done = d["done"] as? Double, let total = d["total"] as? Double, total > 0 {
            return "State: downloading the model, \(Int(done / total * 100))%"
        }
        let busy = (s["busy"] as? [String]) ?? []
        let indexes = busy.filter { $0 != "memory" }
        if !indexes.isEmpty { return "State: indexing \(indexes.joined(separator: ", "))" }
        if !busy.isEmpty { return "State: saving a memory" }
        return s["sessions"] == nil ? "State: counting the index" : "State: idle"
    }

    /// Whether the pond-cloud add-on sends records from this Mac to a hosted pond. A daemon from before this key
    /// gives "Local only".
    static func cloudLine(_ s: [String: Any]?) -> String {
        guard let at = (s?["cloud"] as? [String: Any])?["last_sync"] as? String,
              let date = ISO8601DateFormatter.flexible(at) else { return "Storage: local only" }
        let ago = RelativeDateTimeFormatter().localizedString(for: date, relativeTo: Date())
        let pending = (s?["cloud"] as? [String: Any])?["pending"] as? Int ?? 0
        let review = pending > 0 ? ", \(pending) to review" : ""
        return "Storage: local, and cloud (last sync \(ago)\(review))"
    }

    /// The library page of the hosted pond. Nil until the add-on did a sync with a server that has topics.
    static func libraryPage(_ s: [String: Any]?) -> URL? {
        guard let base = (s?["cloud"] as? [String: Any])?["url"] as? String,
              let url = URL(string: base + "/app#library"), url.scheme == "https" || url.scheme == "http" else { return nil }
        return url
    }

    /// The counts of /status in one line. A daemon from before a count leaves it out.
    static func countLine(_ s: [String: Any]?) -> String? {
        let number = NumberFormatter()
        number.numberStyle = .decimal
        let parts = [("sessions", "session"), ("thoughts", "thought"), ("memories", "memory"), ("repos", "repo")]
            .compactMap { key, one -> String? in
                guard let n = s?[key] as? Int else { return nil }
                let many = one == "memory" ? "memories" : one + "s"
                return "\(number.string(from: n as NSNumber) ?? "\(n)") \(n == 1 ? one : many)"
            }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    /// The net savings of one window of /stats in one line: saved minus spent, for tokens and for time. The
    /// numbers are an estimate from a model of grep hunts. A negative net shows as "spent".
    static func savingsLine(_ label: String, _ w: [String: Any]?) -> String? {
        guard let w else { return nil }
        let n = { (k: String) in (w[k] as? NSNumber)?.doubleValue ?? 0 }
        let lookups = Int(n("lookups"))
        if lookups == 0 { return "\(label) · no lookups" }
        let net = { (v: Double, text: String) in "~\(text) \(v >= 0 ? "saved" : "spent")" }
        let tokens = n("tokens_saved") - n("tokens_spent"), secs = n("seconds_saved") - n("seconds_spent")
        return "\(label) · \(lookups) \(lookups == 1 ? "lookup" : "lookups") · \(net(tokens, tokenText(abs(tokens)))) · \(net(secs, timeText(abs(secs))))"
    }

    static func tokenText(_ v: Double) -> String {
        if v >= 1_000_000 { return String(format: "%.1fM tokens", v / 1_000_000) }
        return v >= 1000 ? "\(Int((v / 1000).rounded()))k tokens" : "\(Int(v)) tokens"
    }

    static func timeText(_ v: Double) -> String {
        if v >= 3600 { return String(format: "%.1f h", v / 3600) }
        return v >= 60 ? "\(Int((v / 60).rounded())) min" : "\(Int(v)) s"
    }

    /// The newest thoughts, from /thoughts. A daemon from before this route gives none.
    static func thoughts() -> [[String: Any]] {
        (call("thoughts")?["thoughts"] as? [[String: Any]]) ?? []
    }

    /// One thought as a menu title: its name, cut at 44 characters, and how long ago it changed.
    static func thoughtTitle(_ t: [String: Any]) -> String {
        var name = (t["name"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty { name = "(no name)" }
        if name.count > 44 { name = name.prefix(43) + "…" }
        let origin = t["origin"] as? [String: Any]
        let app = (origin?["tmux"] as? String).map { _ in "tmux" } ?? (origin?["term"] as? String)
        let place = app.map { (origin?["open"] as? Bool == true ? " · open in " : " · ") + $0 } ?? ""
        guard let date = (t["updated"] as? String).flatMap(ISO8601DateFormatter.flexible) else { return name + place }
        return "\(name) · \(RelativeDateTimeFormatter().localizedString(for: date, relativeTo: Date()))\(place)"
    }
}

extension ISO8601DateFormatter {
    /// A time with or without a fraction of a second.
    static func flexible(_ text: String) -> Date? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: text) { return d }
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: text)
    }
}

/// The `pond` program: in the app when build.sh put it there, else the copy that install made.
@MainActor
enum Program {
    static var path: String? {
        let inApp = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/pond").path
        let installed = ("~/.pond/bin/pond" as NSString).expandingTildeInPath
        // the copy that install made before the rename, until install runs again
        let old = ("~/.pensieve/bin/pensieve" as NSString).expandingTildeInPath
        return [inApp, installed, old].first { FileManager.default.isExecutableFile(atPath: $0) }
    }

    /// Continue a thought with `pond open --there`: in the app where its session ran, or in the pane of a session
    /// that still runs. The menu bar app runs in no terminal, so it names one for a thought with no known app:
    /// iTerm when iTerm runs, else Terminal.
    static func open(thought id: String, name: String) {
        guard let path else { return }
        let iterm = !NSRunningApplication.runningApplications(withBundleIdentifier: "com.googlecode.iterm2").isEmpty
        var env = ProcessInfo.processInfo.environment
        env["TMUX"] = nil
        env["TERM_PROGRAM"] = iterm ? "iTerm.app" : "Apple_Terminal"
        DispatchQueue.global().async {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: path)
            p.arguments = ["open", id, "--there"]
            p.environment = env
            let pipe = Pipe()
            p.standardOutput = pipe
            p.standardError = pipe
            var failure: String?
            do {
                try p.run()
                let out = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
                p.waitUntilExit()
                if p.terminationStatus != 0 { failure = out }
            } catch {
                failure = error.localizedDescription
            }
            if let failure { DispatchQueue.main.async { tell("pond did not open \"\(name)\"", failure) } }
        }
    }

    static func install() {
        confirmAndRun(["install"], "Install pond?",
                      "This starts the daemon at login, adds the MCP server to Claude Code and Codex, and adds the pond skills. "
                      + "It also adds a memory block to ~/.claude/CLAUDE.md and a prompt hook to ~/.claude/settings.json. "
                      + "The hook starts in shadow mode: it logs what it would show and shows nothing.")
    }

    static func uninstall() {
        confirmAndRun(["uninstall"], "Uninstall pond?",
                      "This stops the daemon and removes the MCP server, the skills, the memory block in CLAUDE.md and the "
                      + "prompt hook. The index stays in ~/.pond.")
    }

    static func openData() {
        NSWorkspace.shared.open(URL(fileURLWithPath: ("~/.pond" as NSString).expandingTildeInPath))
    }

    private static func confirmAndRun(_ args: [String], _ title: String, _ text: String) {
        guard let path else { return }
        let ask = NSAlert()
        ask.messageText = title
        ask.informativeText = text
        ask.addButton(withTitle: "Continue")
        ask.addButton(withTitle: "Cancel")
        NSApp.activate(ignoringOtherApps: true)
        guard ask.runModal() == .alertFirstButtonReturn else { return }
        let p = Process()
        p.executableURL = URL(fileURLWithPath: path)
        p.arguments = args
        let pipe = Pipe()
        p.standardOutput = pipe
        p.standardError = pipe
        do {
            try p.run()
            let out = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
            p.waitUntilExit()
            tell(p.terminationStatus == 0 ? "Done" : "The command failed", out)
        } catch {
            tell("The command did not start", error.localizedDescription)
        }
    }

    static func tell(_ title: String, _ text: String) {
        let a = NSAlert()
        a.messageText = title
        a.informativeText = text
        NSApp.activate(ignoringOtherApps: true)
        a.runModal()
    }
}

/// pond has no Dock icon. The menu bar item shows what the daemon does and opens the settings window. All other
/// use is through the `pond` command and the agents' MCP tools.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        item.button?.image = Mark.menuBarImage()
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        TodoAlerts.shared.start()
        // The install script runs install before it opens the app. An app from the disk image offers it here, once.
        let agent = ("~/Library/LaunchAgents/wiki.pond.plist" as NSString).expandingTildeInPath
        if !FileManager.default.fileExists(atPath: agent), !UserDefaults.standard.bool(forKey: "installOffered") {
            UserDefaults.standard.set(true, forKey: "installOffered")
            DispatchQueue.main.async { Program.install() }
        }
        Update.changed = { [weak self] in
            self?.item.button?.image = Mark.menuBarImage(dot: Update.available != nil)
        }
        Update.start()
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        if let r = Update.available {
            menu.addItem(action("Update to pond \(r.version)…", #selector(update)))
            menu.addItem(.separator())
        }
        let status = Daemon.call("status")
        menu.addItem(note(Daemon.stateLine(status)))
        library = Daemon.libraryPage(status)
        menu.addItem(library == nil ? note(Daemon.cloudLine(status)) : action(Daemon.cloudLine(status), #selector(openLibrary)))
        if let count = Daemon.countLine(status) { menu.addItem(note(count)) }
        let stats = status == nil ? nil : Daemon.call("stats")
        let savings = [Daemon.savingsLine("Today", stats?["day"] as? [String: Any]),
                       Daemon.savingsLine("This week", stats?["week"] as? [String: Any])].compactMap { $0 }
        if !savings.isEmpty {
            menu.addItem(.separator())
            menu.addItem(note("Net savings (estimate)"))
            savings.forEach { menu.addItem(note($0)) }
        }
        let offers = (status?["suggest"] as? [[String: Any]]) ?? []
        if !offers.isEmpty {
            menu.addItem(.separator())
            menu.addItem(note("Index these folders?"))
            for o in offers {
                guard let path = o["path"] as? String else { continue }
                let n = o["sessions"] as? Int ?? 0
                let parent = NSMenuItem(title: "\(path) · \(n) sessions", action: nil, keyEquivalent: "")
                let sub = NSMenu()
                let yes = action("Index it", #selector(indexFolder(_:)))
                yes.representedObject = path
                let no = action("Do not ask again", #selector(declineFolder(_:)))
                no.representedObject = path
                sub.addItem(yes)
                sub.addItem(no)
                parent.submenu = sub
                menu.addItem(parent)
            }
        }
        let added = ((status?["index_added"] as? [String]) ?? []).suffix(5)
        if !added.isEmpty {
            menu.addItem(.separator())
            menu.addItem(note("Indexed because you work there often"))
            for path in added.reversed() {
                let parent = NSMenuItem(title: path, action: nil, keyEquivalent: "")
                let sub = NSMenu()
                let stop = action("Stop indexing", #selector(declineFolder(_:)))
                stop.representedObject = path
                sub.addItem(stop)
                parent.submenu = sub
                menu.addItem(parent)
            }
        }
        let due = status == nil ? [] : TodoAlerts.dueNow()
        if !due.isEmpty {
            menu.addItem(.separator())
            menu.addItem(note("Due"))
            for t in due {
                var title = t["title"] as? String ?? (t["text"] as? String ?? "")
                if title.count > 60 { title = title.prefix(59) + "…" }
                guard let thought = t["thought"] as? String, !thought.isEmpty else {
                    menu.addItem(note(title))
                    continue
                }
                let i = action(title, #selector(resume(_:)))
                i.representedObject = [thought, t["thought_name"] as? String ?? ""]
                menu.addItem(i)
            }
        }
        let thoughts = status == nil ? [] : Daemon.thoughts()
        if !thoughts.isEmpty {
            menu.addItem(.separator())
            menu.addItem(note("Resume"))
            for t in thoughts {
                guard let id = t["id"] as? String else { continue }
                let i = action(Daemon.thoughtTitle(t), #selector(resume(_:)))
                i.representedObject = [id, t["name"] as? String ?? ""]
                menu.addItem(i)
            }
        }
        menu.addItem(.separator())
        menu.addItem(action("Check for Updates…", #selector(checkUpdates)))
        menu.addItem(action("Settings…", #selector(openSettings), key: ","))
        menu.addItem(action("Quit", #selector(quit), key: "q"))
    }

    private var library: URL?

    @objc private func openLibrary() {
        if let library { NSWorkspace.shared.open(library) }
    }

    @objc private func indexFolder(_ sender: NSMenuItem) {
        answerFolder(sender, decline: false)
    }

    @objc private func declineFolder(_ sender: NSMenuItem) {
        answerFolder(sender, decline: true)
    }

    private func answerFolder(_ sender: NSMenuItem, decline: Bool) {
        guard let path = sender.representedObject as? String else { return }
        DispatchQueue.global().async {
            let out = Daemon.call("index", post: ["path": path, "decline": decline])
            guard out?["detail"] != nil || out == nil else { return }
            let why = out?["detail"] as? String ?? "pond did not answer."
            DispatchQueue.main.async { Program.tell("pond did not change \(path)", why) }
        }
    }

    @objc private func resume(_ sender: NSMenuItem) {
        guard let pair = sender.representedObject as? [String], pair.count == 2 else { return }
        Program.open(thought: pair[0], name: pair[1])
    }

    @objc private func update() {
        Update.offer()
    }

    @objc private func checkUpdates() {
        Update.check(byHand: true)
    }

    @objc private func openSettings() {
        SettingsWindow.show()
    }

    @objc private func quit() {
        NSApp.terminate(nil)
    }

    private func note(_ title: String) -> NSMenuItem {
        let i = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        i.isEnabled = false
        return i
    }

    private func action(_ title: String, _ selector: Selector, key: String = "") -> NSMenuItem {
        let i = NSMenuItem(title: title, action: selector, keyEquivalent: key)
        i.target = self
        return i
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    let delegate = AppDelegate()
    app.delegate = delegate
    app.run()
}
