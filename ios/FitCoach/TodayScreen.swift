// What to do today: the day's plans, recent plans to start again from, or
// an empty session.

import SwiftUI

struct TodayScreen: View {
    @EnvironmentObject var model: Model

    var body: some View {
        List {
            let todays = model.plans.filter(\.today)
            let recent = model.plans.filter { !$0.today }
            Section("Today") {
                if todays.isEmpty {
                    Text("Nothing planned").foregroundStyle(.secondary)
                }
                ForEach(todays, id: \.id) { plan in PlanRow(plan: plan) }
            }
            if !recent.isEmpty {
                Section("Start again") {
                    ForEach(recent, id: \.id) { plan in PlanRow(plan: plan) }
                }
            }
            Section("Something else") {
                Button("Empty strength session") { model.startEmpty(kind: "strength") }
                Button("Empty physio session") { model.startEmpty(kind: "physio") }
            }
            if let today = model.today {
                Section {
                    Text("Plans from \(today.date), fetched \(fetched(today.fetchedMs))"
                         + (today.upToDate ? "" : "; the computer's records were behind"))
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .navigationTitle("Today")
        .refreshable { await model.refresh() }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                NavigationLink { QueueScreen() } label: { Image(systemName: "tray") }
            }
            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink { SettingsScreen() } label: { Image(systemName: "gear") }
            }
        }
    }

    private func fetched(_ ms: Int64) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(ms) / 1000)
        return date.formatted(.relative(presentation: .named))
    }
}

struct PlanRow: View {
    @EnvironmentObject var model: Model
    let plan: PlanChoice

    var body: some View {
        Button { model.start(plan: plan) } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(plan.name).font(.headline)
                Text("\(plan.kind.capitalized) · \(plan.exercises) exercises"
                     + (plan.today ? "" : " · last planned \(plan.date)"))
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}
