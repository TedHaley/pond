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

    /// The counts of /status, one line for each. A daemon from before a count leaves its line out.
    static func countLines(_ s: [String: Any]?) -> [String] {
        let number = NumberFormatter()
        number.numberStyle = .decimal
        return [("sessions", "session"), ("thoughts", "thought"), ("memories", "memory"), ("artifacts", "artifact"), ("skills", "skill"), ("repos", "repo")]
            .compactMap { key, one in
                guard let n = s?[key] as? Int else { return nil }
                let many = one == "memory" ? "memories" : one + "s"
                return "\(number.string(from: n as NSNumber) ?? "\(n)") \(n == 1 ? one : many)"
            }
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
        // The install script runs install before it opens the app. An app from the disk image offers it here, once.
        let agent = ("~/Library/LaunchAgents/wiki.pond.plist" as NSString).expandingTildeInPath
        if !FileManager.default.fileExists(atPath: agent), !UserDefaults.standard.bool(forKey: "installOffered") {
            UserDefaults.standard.set(true, forKey: "installOffered")
            DispatchQueue.main.async { Program.install() }
        }
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let status = Daemon.call("status")
        menu.addItem(note(Daemon.stateLine(status)))
        library = Daemon.libraryPage(status)
        menu.addItem(library == nil ? note(Daemon.cloudLine(status)) : action(Daemon.cloudLine(status), #selector(openLibrary)))
        let counts = Daemon.countLines(status)
        if !counts.isEmpty {
            menu.addItem(.separator())
            counts.forEach { menu.addItem(note($0)) }
        }
        menu.addItem(.separator())
        menu.addItem(action("Settings…", #selector(openSettings), key: ","))
        menu.addItem(action("Quit", #selector(quit), key: "q"))
    }

    private var library: URL?

    @objc private func openLibrary() {
        if let library { NSWorkspace.shared.open(library) }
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
