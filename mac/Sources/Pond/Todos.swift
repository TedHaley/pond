import AppKit
import UserNotifications

/// Due todos as macOS notifications. Every CHECK_SECONDS the app asks the daemon's /todos/due for the due todos
/// with no notification yet, shows one notification for each, and tells the daemon at /todos/notified. A click on
/// a notification opens the todo's thought with `pond open --there`.
@MainActor
final class TodoAlerts: NSObject, @preconcurrency UNUserNotificationCenterDelegate {
    static let shared = TodoAlerts()
    private static let CHECK_SECONDS: TimeInterval = 300
    private var timer: Timer?

    func start() {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.requestAuthorization(options: [.alert, .sound]) { _, _ in }
        timer = Timer.scheduledTimer(withTimeInterval: Self.CHECK_SECONDS, repeats: true) { _ in
            Task { @MainActor in TodoAlerts.shared.check() }
        }
        check()
    }

    /// The due todos with no notification yet. A daemon from before this route, or one that does not run, gives none.
    nonisolated static func fetch() -> [[String: Any]] {
        (Daemon.call("todos/due")?["todos"] as? [[String: Any]]) ?? []
    }

    func check() {
        DispatchQueue.global().async {
            let todos = TodoAlerts.fetch()
            guard !todos.isEmpty else { return }
            let center = UNUserNotificationCenter.current()
            center.getNotificationSettings { settings in
                guard settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional else { return }
                var shown: [String] = []
                for t in todos {
                    guard let id = t["id"] as? String else { continue }
                    let c = UNMutableNotificationContent()
                    c.title = t["title"] as? String ?? (t["text"] as? String ?? id)
                    if let name = t["thought_name"] as? String, !name.isEmpty {
                        c.body = "\(name) · click to resume"
                    }
                    c.sound = .default
                    c.userInfo = ["thought": t["thought"] as? String ?? "", "name": t["thought_name"] as? String ?? ""]
                    center.add(UNNotificationRequest(identifier: "pond-todo-\(id)", content: c, trigger: nil))
                    shown.append(id)
                }
                if !shown.isEmpty { _ = Daemon.call("todos/notified", post: ["ids": shown]) }
            }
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
