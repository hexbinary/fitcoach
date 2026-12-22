// The queue of what hasn't reached the computer, and settings.

import SwiftUI

struct QueueScreen: View {
    @EnvironmentObject var model: Model

    var body: some View {
        List {
            if model.queue.isEmpty {
                Text("Everything has reached the computer.").foregroundStyle(.secondary)
            }
            ForEach(model.queue, id: \.item) { item in
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text(item.what.capitalized).font(.headline)
                        Text(item.name).font(.caption.monospaced()).lineLimit(1)
                    }
                    if item.refused {
                        Text(item.message ?? "Refused").foregroundStyle(.orange)
                        ForEach(item.problems, id: \.self) { problem in
                            Text(problem).font(.caption)
                        }
                        Button("Send again") { model.retry(item) }
                    } else {
                        Text("Waiting · tried \(item.attempts) times").font(.caption)
                        if let error = item.lastError {
                            Text(error).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        .navigationTitle("Not sent yet")
        .refreshable { await model.sync() }
        .onAppear { model.reload() }
    }
}

struct SettingsScreen: View {
    @EnvironmentObject var model: Model

    var body: some View {
        Form {
            Section {
                TextField("https://your-mac.your-tailnet.ts.net", text: $model.server)
                    .textInputAutocapitalization(.never)
                    .keyboardType(.URL)
                    .autocorrectionDisabled()
                Button("Check") { Task { await model.refresh() } }
                if let connected = model.connected {
                    Text(connected ? "Reached the computer" : "Not reachable")
                        .foregroundStyle(connected ? .green : .orange)
                }
            } header: {
                Text("The computer")
            } footer: {
                Text("The address `tailscale serve status` shows on the computer running `fitcoach serve`.")
            }
            Section("Weight") {
                Picker("Step", selection: $model.weightStep) {
                    Text("1").tag(1.0)
                    Text("2.5").tag(2.5)
                    Text("5").tag(5.0)
                    Text("10").tag(10.0)
                }
                .pickerStyle(.segmented)
            }
        }
        .navigationTitle("Settings")
    }
}
