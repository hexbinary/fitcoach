// What the screens show and do. Every rule lives in the Rust core
// (crates/mobile); this only calls it, passes the time, and sends what it
// asks to send.

import Foundation
import SwiftUI

@MainActor
final class Model: ObservableObject {
    @Published var session: SessionView?
    @Published var plans: [PlanChoice] = []
    @Published var catalog: [CatalogEntry] = []
    @Published var today: TodayInfo?
    @Published var status = QueueStatus(waiting: 0, refused: 0, lastError: nil)
    @Published var queue: [QueueItem] = []
    @Published var problem: Problem?
    @Published var connected: Bool?
    @Published var syncing = false

    @AppStorage("server") var server = ""
    @AppStorage("weightStep") var weightStep = 5.0

    let core: Core
    let timers = Timers()

    struct Problem: Identifiable {
        let id = UUID()
        let message: String
        let problems: [String]
    }

    init() {
        let folder = FileManager.default
            .urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("fitcoach", isDirectory: true)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        do {
            core = try Core.open(dir: folder.path)
        } catch {
            fatalError("the app's own folder can't be used: \(error)")
        }
        reload()
    }

    // MARK: Time, passed to the core with every call that needs it.

    var nowMs: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }
    var offset: Int32 { Int32(TimeZone.current.secondsFromGMT()) }

    static func day(_ date: Date = Date()) -> String {
        let format = DateFormatter()
        format.calendar = Calendar(identifier: .gregorian)
        format.locale = Locale(identifier: "en_US_POSIX")
        format.dateFormat = "yyyy-MM-dd"
        return format.string(from: date)
    }

    // MARK: Reading what the core keeps.

    func reload() {
        session = core.session()
        plans = core.plans()
        catalog = core.catalog()
        today = core.today()
        status = (try? core.status()) ?? status
        queue = (try? core.queue()) ?? []
    }

    /// Runs a change and shows what went wrong, if anything.
    func run(_ work: () throws -> Void) {
        do {
            try work()
        } catch let MobileError.Refused(message, problems) {
            problem = Problem(message: message, problems: problems)
        } catch let MobileError.Failed(message) {
            problem = Problem(message: message, problems: [])
        } catch {
            problem = Problem(message: "\(error)", problems: [])
        }
        reload()
    }

    // MARK: Sessions.

    func start(plan: PlanChoice) {
        run { session = try core.startPlan(planId: plan.id, nowMs: nowMs, utcOffsetS: offset) }
    }

    func startEmpty(kind: String) {
        let name = kind == "physio" ? "Physio" : "Strength"
        run { session = try core.startEmpty(name: name, kind: kind, nowMs: nowMs, utcOffsetS: offset) }
    }

    func edit(_ exercise: Int, _ set: Int, _ change: (inout SetValues) -> Void) {
        guard let current = session?.exercises[exercise].sets[set] else { return }
        var values = SetValues(
            weight: current.weight, reps: current.reps, rir: current.rir,
            holdS: current.holdS, fatigue: current.fatigue, kind: current.kind)
        change(&values)
        run { session = try core.editSet(exercise: UInt32(exercise), set: UInt32(set), values: values) }
    }

    /// Done, or not done again. Done starts the rest timer.
    func toggle(_ exercise: Int, _ set: Int) {
        guard let current = session?.exercises[exercise].sets[set] else { return }
        if current.done {
            run { session = try core.undoSet(exercise: UInt32(exercise), set: UInt32(set)) }
        } else {
            run { session = try core.confirmSet(exercise: UInt32(exercise), set: UInt32(set), nowMs: nowMs) }
            timers.rest(seconds: Int(core.restS(exercise: UInt32(exercise))))
        }
    }

    func addSet(_ exercise: Int) {
        run { session = try core.addSet(exercise: UInt32(exercise)) }
    }

    func removeSet(_ exercise: Int, _ set: Int) {
        run { session = try core.removeSet(exercise: UInt32(exercise), set: UInt32(set)) }
    }

    func add(exercise id: String) {
        run { session = try core.addExercise(exercise: id) }
    }

    func notes(_ text: String) {
        run { session = try core.setNotes(notes: text) }
    }

    func attach(_ exercise: Int, _ set: Int?, file: URL) {
        run {
            session = try core.attach(
                exercise: UInt32(exercise), set: set.map { UInt32($0) }, path: file.path)
        }
        try? FileManager.default.removeItem(at: file)
    }

    func finish() {
        run {
            _ = try core.finish(nowMs: nowMs)
            timers.stop()
        }
        Task { await sync() }
    }

    func discard() {
        run {
            try core.discard()
            timers.stop()
        }
    }

    // MARK: The server.

    private func url(_ path: String) -> URL? {
        let base = server.trimmingCharacters(in: .whitespaces)
            .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard !base.isEmpty else { return nil }
        return URL(string: base + path)
    }

    func mediaURL(_ name: String) -> URL? { url("/api/media/\(name)") }

    /// Asks for today's plans and the catalog, then sends what is waiting.
    func refresh() async {
        guard let url = url(core.todayPath(date: Model.day())) else {
            problem = Problem(message: "Set the computer's address in Settings first.", problems: [])
            return
        }
        do {
            let (data, response) = try await Server.session.data(from: url)
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            guard code == 200 else {
                connected = false
                problem = Problem(message: "The computer answered \(code).", problems: [])
                return
            }
            connected = true
            run { _ = try core.setToday(body: data, nowMs: nowMs) }
        } catch {
            connected = false
        }
        await sync()
    }

    /// Sends the queue in order until it is empty or something stops it.
    func sync() async {
        guard !syncing else { return }
        syncing = true
        defer {
            syncing = false
            reload()
        }
        while let request = try? core.nextRequest() {
            guard let url = url(request.path) else { return }
            var asked = URLRequest(url: url)
            asked.httpMethod = request.method
            asked.setValue(request.contentType, forHTTPHeaderField: "Content-Type")
            do {
                let (data, response) = try await Server.session.upload(for: asked, from: request.body)
                let code = (response as? HTTPURLResponse)?.statusCode ?? 0
                connected = true
                let after = try core.answered(item: request.item, status: UInt16(code), body: data)
                status = after
                if !(200..<300).contains(code) && code != 422 { return }
            } catch {
                connected = false
                status = (try? core.notSent(item: request.item, error: error.localizedDescription)) ?? status
                return
            }
        }
    }

    func retry(_ item: QueueItem) {
        run { status = try core.retry(item: item.item) }
        Task { await sync() }
    }
}

enum Server {
    static let session: URLSession = {
        let config = URLSessionConfiguration.default
        config.timeoutIntervalForRequest = 20
        config.timeoutIntervalForResource = 600
        config.waitsForConnectivity = false
        return URLSession(configuration: config)
    }()
}
