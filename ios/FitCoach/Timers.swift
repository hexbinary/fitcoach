// The rest and hold timers. The countdown runs in the app; a local
// notification at the end makes the phone buzz with the screen locked.
// Local notifications need no Apple push service, so free signing is fine.

import Foundation
import UIKit
import UserNotifications

@MainActor
final class Timers: ObservableObject {
    enum Kind { case rest, hold }

    @Published var kind: Kind?
    @Published var ends: Date?
    @Published var left = 0

    private var ticker: Timer?
    private let id = "fitcoach.timer"

    init() {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    func rest(seconds: Int) { start(.rest, seconds: seconds) }
    func hold(seconds: Int) { start(.hold, seconds: seconds) }

    func start(_ kind: Kind, seconds: Int) {
        stop()
        guard seconds > 0 else { return }
        self.kind = kind
        ends = Date().addingTimeInterval(TimeInterval(seconds))
        left = seconds
        let content = UNMutableNotificationContent()
        content.title = kind == .rest ? "Rest is over" : "Hold done"
        content.sound = .default
        content.interruptionLevel = .timeSensitive
        let trigger = UNTimeIntervalNotificationTrigger(timeInterval: TimeInterval(seconds), repeats: false)
        UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: id, content: content, trigger: trigger))
        ticker = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.tick() }
        }
    }

    func add(seconds: Int) {
        guard let kind, let ends else { return }
        let remaining = Int(ends.timeIntervalSinceNow.rounded()) + seconds
        start(kind, seconds: max(remaining, 1))
    }

    func stop() {
        ticker?.invalidate()
        ticker = nil
        kind = nil
        ends = nil
        left = 0
        UNUserNotificationCenter.current().removePendingNotificationRequests(withIdentifiers: [id])
    }

    private func tick() {
        guard let ends else { return }
        left = max(0, Int(ends.timeIntervalSinceNow.rounded(.up)))
        if left == 0 {
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            stop()
        }
    }
}
