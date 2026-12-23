// The logging screen: every set filled in, one tap to mark it done.

import PhotosUI
import SwiftUI

struct SessionScreen: View {
    @EnvironmentObject var model: Model
    @EnvironmentObject var timers: Timers
    @State private var adding = false
    @State private var confirmDiscard = false
    @State private var notes = ""

    var body: some View {
        if let session = model.session {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 16) {
                    ForEach(Array(session.exercises.enumerated()), id: \.offset) { at, exercise in
                        ExerciseCard(at: at, exercise: exercise, unit: session.unit)
                    }
                    Button { adding = true } label: {
                        Label("Add an exercise", systemImage: "plus")
                    }
                    .padding(.horizontal)
                    TextField("Notes for the coach", text: $notes, axis: .vertical)
                        .textFieldStyle(.roundedBorder)
                        .padding(.horizontal)
                        .onSubmit { model.notes(notes) }
                    Button {
                        model.notes(notes)
                        model.finish()
                    } label: {
                        Text("Finish · \(session.doneSets) of \(session.totalSets) sets done")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .padding(.horizontal)
                    .disabled(session.doneSets == 0)
                }
                .padding(.vertical)
            }
            .safeAreaInset(edge: .top) { TimerBar() }
            .navigationTitle(session.name)
            .navigationBarTitleDisplayMode(.inline)
            .onAppear { notes = session.notes ?? "" }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Discard", role: .destructive) { confirmDiscard = true }
                }
            }
            .confirmationDialog("Discard this session? Nothing of it is kept.",
                                isPresented: $confirmDiscard, titleVisibility: .visible) {
                Button("Discard", role: .destructive) { model.discard() }
            }
            .sheet(isPresented: $adding) { AddExercise() }
        }
    }
}

struct TimerBar: View {
    @EnvironmentObject var timers: Timers

    var body: some View {
        if let kind = timers.kind {
            HStack {
                Image(systemName: kind == .rest ? "timer" : "hourglass")
                Text(kind == .rest ? "Rest" : "Hold")
                Spacer()
                Text(String(format: "%d:%02d", timers.left / 60, timers.left % 60))
                    .font(.title2.monospacedDigit().bold())
                Button("+15 s") { timers.add(seconds: 15) }.buttonStyle(.bordered)
                Button { timers.stop() } label: { Image(systemName: "xmark") }
                    .buttonStyle(.bordered)
            }
            .padding(.horizontal)
            .padding(.vertical, 8)
            .background(.thinMaterial)
        }
    }
}

struct ExerciseCard: View {
    @EnvironmentObject var model: Model
    let at: Int
    let exercise: ExerciseView
    let unit: String
    @State private var picked: PhotosPickerItem?
    @State private var showInfo = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(exercise.name).font(.title3.bold())
                Spacer()
                Button { showInfo.toggle() } label: { Image(systemName: "info.circle") }
                PhotosPicker(selection: $picked, matching: .any(of: [.videos, .images])) {
                    Image(systemName: exercise.files > 0 ? "video.fill" : "video.badge.plus")
                }
            }
            if let note = exercise.note {
                Text(note).font(.callout).foregroundStyle(.blue)
            }
            if let clinician = exercise.clinician {
                // A clinician's words are a hard limit: shown as given.
                VStack(alignment: .leading, spacing: 2) {
                    Text(clinician).font(.callout)
                    if let from = exercise.clinicianFrom {
                        Text(from).font(.caption2).foregroundStyle(.secondary)
                    }
                }
                .padding(8)
                .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
                .lineLimit(showInfo ? nil : 3)
            }
            if showInfo {
                Info(exercise: exercise)
            }
            ForEach(exercise.history, id: \.self) { line in
                Text(line).font(.caption).foregroundStyle(.secondary)
            }
            if let next = exercise.next {
                // A default to consider: the plan's weight stays in the sets.
                Text(next).font(.caption).foregroundStyle(.blue)
            }
            ForEach(Array(exercise.sets.enumerated()), id: \.offset) { index, set in
                SetRow(exercise: at, index: index, set: set, mode: exercise.mode,
                       load: exercise.load, unit: unit)
            }
            Button { model.addSet(at) } label: { Label("Set", systemImage: "plus") }
                .font(.callout)
        }
        .padding()
        .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 12))
        .padding(.horizontal)
        .onChange(of: picked) { _, item in
            guard let item else { return }
            Task {
                if let file = try? await item.loadTransferable(type: PickedFile.self) {
                    // To the last set done, or the exercise if none is.
                    let lastDone = exercise.sets.lastIndex(where: \.done)
                    model.attach(at, lastDone, file: file.url)
                }
                picked = nil
            }
        }
    }
}

struct Info: View {
    @EnvironmentObject var model: Model
    let exercise: ExerciseView

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let setup = exercise.setup {
                Text(setup).font(.callout)
            }
            ForEach(exercise.cues, id: \.self) { cue in
                Label(cue, systemImage: "quote.bubble").font(.callout)
            }
            ScrollView(.horizontal) {
                HStack {
                    ForEach(exercise.pictures, id: \.self) { name in
                        AsyncImage(url: model.mediaURL(name)) { image in
                            image.resizable().scaledToFit()
                        } placeholder: {
                            Color.gray.opacity(0.2)
                        }
                        .frame(height: 140)
                    }
                }
            }
        }
    }
}

/// A photo or video from the library, copied to a file the core can read.
struct PickedFile: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) { try copy(from: $0.file) }
        FileRepresentation(importedContentType: .image) { try copy(from: $0.file) }
    }

    private static func copy(from file: URL) throws -> PickedFile {
        let to = FileManager.default.temporaryDirectory
            .appendingPathComponent(UUID().uuidString)
            .appendingPathExtension(file.pathExtension.lowercased())
        try FileManager.default.copyItem(at: file, to: to)
        return PickedFile(url: to)
    }
}

struct AddExercise: View {
    @EnvironmentObject var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var search = ""

    var body: some View {
        NavigationStack {
            List(model.catalog.filter { search.isEmpty || $0.name.localizedCaseInsensitiveContains(search) },
                 id: \.id) { entry in
                Button {
                    model.add(exercise: entry.id)
                    dismiss()
                } label: {
                    VStack(alignment: .leading) {
                        Text(entry.name)
                        Text(entry.mode.replacingOccurrences(of: "_", with: " ")
                             + (entry.unilateral ? " · one side at a time" : ""))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            .searchable(text: $search)
            .navigationTitle("Add an exercise")
            .toolbar { Button("Cancel") { dismiss() } }
        }
    }
}
