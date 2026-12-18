import AppKit

/// Finds a newer pond release on GitHub and installs it. The app asks 30 s after it starts and then once a day,
/// unless the setting `update_check` is off. The request sends nothing about the user or the index.
@MainActor
enum Update {
    struct Release {
        let version: String
        let tag: String
        let notes: String
    }

    nonisolated static let repo = "TedHaley/pond"
    private static let skipKey = "updateSkipped"
    /// The file that the install command writes when it fails. The app shows it at its next start.
    static let failedFile = ("~/.pond/update-failed.log" as NSString).expandingTildeInPath

    /// The newer release that the last check found. Nil: none, or the user skipped it.
    private(set) static var available: Release?
    /// Called on the main thread when `available` changes.
    static var changed: (() -> Void)?

    static var current: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
    }

    static func start() {
        reportFailure()
        DispatchQueue.main.asyncAfter(deadline: .now() + 30) { check(byHand: false) }
        Timer.scheduledTimer(withTimeInterval: 24 * 3600, repeats: true) { _ in
            MainActor.assumeIsolated { check(byHand: false) }
        }
    }

    /// `byHand`: the user chose "Check for Updates…". It runs also when the setting is off, and it always answers.
    static func check(byHand: Bool) {
        Task.detached {
            if !byHand, Daemon.call("settings")?["update_check"] as? Bool == false { return }
            let found = latest()
            await MainActor.run { finish(found, byHand: byHand) }
        }
    }

    private static func finish(_ found: Result<Release, Error>, byHand: Bool) {
        switch found {
        case .success(let r) where newer(r.version, than: current):
            let skipped = UserDefaults.standard.string(forKey: skipKey) == r.version
            available = skipped && !byHand ? nil : r
            changed?()
            if byHand { offer() }
        case .success:
            available = nil
            changed?()
            if byHand { Program.tell("pond is up to date", "This is pond \(current), the newest version.") }
        case .failure(let e):
            if byHand { Program.tell("pond did not reach GitHub", e.localizedDescription) }
        }
    }

    /// The newest published release, from the GitHub API.
    nonisolated static func latest() -> Result<Release, Error> {
        var r = URLRequest(url: URL(string: "https://api.github.com/repos/\(repo)/releases/latest")!)
        r.timeoutInterval = 15
        r.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        var out: Result<Release, Error> = .failure(URLError(.badServerResponse))
        let done = DispatchSemaphore(value: 0)
        URLSession.shared.dataTask(with: r) { data, _, error in
            defer { done.signal() }
            if let error { out = .failure(error); return }
            guard let j = data.flatMap({ try? JSONSerialization.jsonObject(with: $0) }) as? [String: Any],
                  let tag = j["tag_name"] as? String else { return }
            let version = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
            out = .success(Release(version: version, tag: tag, notes: j["body"] as? String ?? ""))
        }.resume()
        done.wait()
        return out
    }

    /// Compares dotted version numbers part by part: 0.10.0 is newer than 0.9.1.
    nonisolated static func newer(_ a: String, than b: String) -> Bool {
        let x = a.split(separator: ".").map { Int($0) ?? 0 }, y = b.split(separator: ".").map { Int($0) ?? 0 }
        for i in 0..<max(x.count, y.count) {
            let p = i < x.count ? x[i] : 0, q = i < y.count ? y[i] : 0
            if p != q { return p > q }
        }
        return false
    }

    /// The first paragraph of the release notes, without the install line that release.sh adds.
    nonisolated static func summary(_ notes: String) -> String {
        let first = notes.components(separatedBy: "\n\n").first { !$0.hasPrefix("**Install:**") } ?? ""
        return first.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Asks the user: Update, Later or Skip this version.
    static func offer() {
        guard let r = available else { return }
        let a = NSAlert()
        a.messageText = "pond \(r.version) is available"
        let what = summary(r.notes)
        a.informativeText = (what.isEmpty ? "" : what + "\n\n")
            + "You have pond \(current). The update replaces the app and the pond program, and keeps your index and settings."
        a.addButton(withTitle: "Update")
        a.addButton(withTitle: "Later")
        a.addButton(withTitle: "Skip This Version")
        NSApp.activate(ignoringOtherApps: true)
        switch a.runModal() {
        case .alertFirstButtonReturn:
            install(r)
        case .alertThirdButtonReturn:
            UserDefaults.standard.set(r.version, forKey: skipKey)
            available = nil
            changed?()
        default:
            break
        }
    }

    /// Runs the install script of that release in a process that outlives the app: the script quits the app,
    /// replaces it, runs `pond install`, and the process opens the app again.
    static func install(_ r: Release) {
        let script = """
        log="$HOME/.pond/update.log"
        if curl -fsSL "https://raw.githubusercontent.com/$POND_REPO/$POND_REF/install.sh" | sh >"$log" 2>&1; then
          rm -f "$POND_FAILED"
        else
          cp "$log" "$POND_FAILED"
        fi
        open "$POND_APP"
        """
        var env = ProcessInfo.processInfo.environment
        env["POND_REPO"] = repo
        env["POND_REF"] = r.tag
        env["POND_APP"] = Bundle.main.bundlePath
        env["POND_NO_START"] = "1"
        env["POND_FAILED"] = failedFile
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/bin/sh")
        p.arguments = ["-c", script]
        p.environment = env
        p.standardInput = FileHandle.nullDevice
        p.standardOutput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        do {
            try p.run()
        } catch {
            Program.tell("The update did not start", error.localizedDescription)
        }
    }

    /// Shows the end of the log of an update that failed, once.
    private static func reportFailure() {
        guard let log = try? String(contentsOfFile: failedFile, encoding: .utf8) else { return }
        try? FileManager.default.removeItem(atPath: failedFile)
        let tail = log.split(separator: "\n").suffix(8).joined(separator: "\n")
        DispatchQueue.main.async {
            Program.tell("The pond update failed", "pond \(current) still runs. The log ends with:\n\n\(tail)")
        }
    }
}
