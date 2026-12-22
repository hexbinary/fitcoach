// One set: filled in already, so most sets take one tap on the circle.
// Weight in steps, reps ±1, RIR 0/1/2/3+, a hold timer, or fatigue.

import SwiftUI

struct SetRow: View {
    @EnvironmentObject var model: Model
    @EnvironmentObject var timers: Timers
    let exercise: Int
    let index: Int
    let set: SetView
    let mode: String
    let load: String
    let unit: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                Button { model.toggle(exercise, index) } label: {
                    Image(systemName: set.done ? "checkmark.circle.fill" : "circle")
                        .font(.title)
                        .foregroundStyle(set.done ? .green : .secondary)
                }
                .buttonStyle(.plain)
                if let side = set.side {
                    Text(side == "left" ? "L" : "R").font(.headline.monospaced())
                }
                if set.kind != "working" {
                    Text(set.kind).font(.caption).foregroundStyle(.secondary)
                }
                if load != "none" {
                    Stepper(value: weight, step: model.weightStep) {
                        Text(set.weight.map { "\(number($0)) \(unit)" } ?? "– \(unit)")
                            .monospacedDigit()
                    }
                    .labelsHidden()
                    Text(set.weight.map { "\(number($0))" } ?? "–").monospacedDigit().frame(minWidth: 36)
                }
                if mode == "hold" {
                    holdControls
                } else {
                    Stepper(value: reps, in: 0...100) { EmptyView() }.labelsHidden()
                    Text(set.reps.map { "× \($0)" } ?? "× –").monospacedDigit().frame(minWidth: 40)
                }
                Spacer(minLength: 0)
                if set.files > 0 { Image(systemName: "video.fill").font(.caption) }
            }
            if mode == "reps" {
                Picker("RIR", selection: rir) {
                    Text("RIR –").tag(UInt8?.none)
                    ForEach([UInt8(0), 1, 2, 3], id: \.self) { value in
                        Text(value == 3 ? "3+" : "\(value)").tag(UInt8?.some(value))
                    }
                }
                .pickerStyle(.segmented)
            } else if mode == "to_fatigue" {
                Picker("Fatigue", selection: fatigue) {
                    Text("–").tag(String?.none)
                    Text("None").tag(String?.some("none"))
                    Text("Some").tag(String?.some("some"))
                    Text("Fatigued").tag(String?.some("fatigued"))
                    Text("Form lost").tag(String?.some("form_lost"))
                }
                .pickerStyle(.segmented)
            }
        }
        .opacity(set.done ? 0.7 : 1)
        .contextMenu {
            Button("Warm-up") { model.edit(exercise, index) { $0.kind = "warmup" } }
            Button("Working") { model.edit(exercise, index) { $0.kind = "working" } }
            if !set.done {
                Button("Remove set", role: .destructive) { model.removeSet(exercise, index) }
            }
        }
    }

    private var holdControls: some View {
        HStack(spacing: 6) {
            Stepper(value: hold, in: 0...600, step: 5) { EmptyView() }.labelsHidden()
            Text(set.holdS.map { "\($0) s" } ?? "– s").monospacedDigit().frame(minWidth: 44)
            Button {
                timers.hold(seconds: Int(set.holdS ?? 0))
            } label: {
                Image(systemName: "play.fill")
            }
            .buttonStyle(.bordered)
            .disabled((set.holdS ?? 0) == 0)
        }
    }

    // Each binding sends the whole set back through the core.

    private var weight: Binding<Double> {
        Binding(get: { set.weight ?? 0 }, set: { value in
            model.edit(exercise, index) { $0.weight = max(0, value) }
        })
    }

    private var reps: Binding<Int> {
        Binding(get: { Int(set.reps ?? 0) }, set: { value in
            model.edit(exercise, index) { $0.reps = value > 0 ? UInt32(value) : nil }
        })
    }

    private var hold: Binding<Int> {
        Binding(get: { Int(set.holdS ?? 0) }, set: { value in
            model.edit(exercise, index) { $0.holdS = value > 0 ? UInt32(value) : nil }
        })
    }

    private var rir: Binding<UInt8?> {
        Binding(get: { set.rir }, set: { value in model.edit(exercise, index) { $0.rir = value } })
    }

    private var fatigue: Binding<String?> {
        Binding(get: { set.fatigue }, set: { value in model.edit(exercise, index) { $0.fatigue = value } })
    }

    private func number(_ value: Double) -> String {
        value.rounded() == value ? String(Int(value)) : String(format: "%.1f", value)
    }
}
