import AppKit
import UserNotifications

/// Due todos as macOS notifications. Every CHECK_SECONDS the app asks the daemon's /todos/due for the due todos
/// with no notification yet, shows one notification for each, and tells the daemon at /todos/notified.
///
/// An app with an ad-hoc signature gets "Notifications are not allowed for this application" from the
/// notification center. Then the app shows the notification with `osascript` instead. macOS shows that one as a
/// notification of Script Editor, and a click on it does not open the thought: the Due section of the menu does.
@MainActor
final class TodoAlerts: NSObject, @preconcurrency UNUserNotificationCenterDelegate {
    static let shared = TodoAlerts()
    private static let CHECK_SECONDS: TimeInterval = 300
    private var timer: Timer?

    func start() {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.requestAuthorization(options: [.alert, .sound]) { granted, error in
            NSLog("pond todo notifications: granted=\(granted) error=\(String(describing: error))")
            Task { @MainActor in TodoAlerts.shared.check() }
        }
        timer = Timer.scheduledTimer(withTimeInterval: Self.CHECK_SECONDS, repeats: true) { _ in
            Task { @MainActor in TodoAlerts.shared.check() }
        }
    }

    /// The due todos with no notification yet. A daemon from before this route, or one that does not run, gives none.
    nonisolated static func fetch() -> [[String: Any]] {
        (Daemon.call("todos/due")?["todos"] as? [[String: Any]]) ?? []
    }

    /// Every due todo, notified or not.
    nonisolated static func dueNow() -> [[String: Any]] {
        (Daemon.call("todos/due/all")?["todos"] as? [[String: Any]]) ?? []
    }

    func check() {
        DispatchQueue.global().async {
            let todos = TodoAlerts.fetch()
            guard !todos.isEmpty else { return }
            UNUserNotificationCenter.current().getNotificationSettings { settings in
                let native = settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional
                var shown: [String] = []
                for t in todos {
                    guard let id = t["id"] as? String else { continue }
                    let title = t["title"] as? String ?? (t["text"] as? String ?? id)
                    let name = t["thought_name"] as? String ?? ""
                    if native {
                        TodoAlerts.post(id: id, title: title, name: name, thought: t["thought"] as? String ?? "")
                    } else if !TodoAlerts.script(title: title, name: name) {
                        continue
                    }
                    shown.append(id)
                }
                if !shown.isEmpty { _ = Daemon.call("todos/notified", post: ["ids": shown]) }
            }
        }
    }

    nonisolated private static func post(id: String, title: String, name: String, thought: String) {
        let c = UNMutableNotificationContent()
        c.title = title
        if !name.isEmpty { c.body = "\(name) · click to resume" }
        c.sound = .default
        c.userInfo = ["thought": thought, "name": name]
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "pond-todo-\(id)", content: c, trigger: nil))
    }

    /// The notification through `osascript`. The texts go in as arguments, so they need no quoting. False: it failed.
    nonisolated private static func script(title: String, name: String) -> Bool {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        let body = name.isEmpty ? "Open the pond menu to resume" : "\(name) · open the pond menu to resume"
        p.arguments = ["-e", "on run argv", "-e", "display notification (item 2 of argv) with title \"pond\" subtitle (item 1 of argv) sound name \"default\"",
                       "-e", "end run", title, body]
        do {
            try p.run()
            p.waitUntilExit()
            return p.terminationStatus == 0
        } catch {
            NSLog("pond todo notifications: osascript did not start: \(error)")
            return false
        }
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                withCompletionHandler done: @escaping () -> Void) {
        let info = response.notification.request.content.userInfo
        if let thought = info["thought"] as? String, !thought.isEmpty {
            Program.open(thought: thought, name: info["name"] as? String ?? "")
        }
        done()
    }

    /// The menu bar item is the app's only window, so a notification shows also while the app is in front.
    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void) {
        done([.banner, .sound])
    }
}
