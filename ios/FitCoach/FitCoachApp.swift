// The iPhone app (ADR-0006): today's sessions and the logging screen.

import SwiftUI
import UserNotifications

@main
struct FitCoachApp: App {
    @StateObject private var model = Model()
    @Environment(\.scenePhase) private var phase

    init() {
        UNUserNotificationCenter.current().delegate = Banner.shared
    }

    var body: some Scene {
        WindowGroup {
            Root()
                .environmentObject(model)
                .environmentObject(model.timers)
        }
        .onChange(of: phase) { _, now in
            if now == .active { Task { await model.refresh() } }
        }
    }
}

/// Shows the timer's notification even while the app is open.
final class Banner: NSObject, UNUserNotificationCenterDelegate {
    static let shared = Banner()

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .sound]
    }
}

struct Root: View {
    @EnvironmentObject var model: Model

    var body: some View {
        NavigationStack {
            Group {
                if model.session != nil {
                    SessionScreen()
                } else {
                    TodayScreen()
                }
            }
            .safeAreaInset(edge: .bottom) { StatusLine() }
        }
        .alert(
            model.problem?.message ?? "",
            isPresented: Binding(get: { model.problem != nil }, set: { if !$0 { model.problem = nil } })
        ) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(model.problem?.problems.joined(separator: "\n") ?? "")
        }
    }
}

/// Never silent about what hasn't reached the computer.
struct StatusLine: View {
    @EnvironmentObject var model: Model

    var body: some View {
        let s = model.status
        HStack(spacing: 6) {
            if model.syncing {
                ProgressView().controlSize(.mini)
                Text("Sending…")
            } else if s.refused > 0 {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                Text("\(s.refused) refused: see the queue")
            } else if s.waiting > 0 {
                Image(systemName: "tray.full").foregroundStyle(.secondary)
                Text("\(s.waiting) waiting" + (model.connected == false ? ", computer not reachable" : ""))
            } else if model.connected == false {
                Image(systemName: "wifi.slash").foregroundStyle(.secondary)
                Text("Computer not reachable; logging still works")
            } else {
                Image(systemName: "checkmark.circle").foregroundStyle(.green)
                Text("Everything sent")
            }
        }
        .font(.footnote)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 6)
        .background(.bar)
    }
}
