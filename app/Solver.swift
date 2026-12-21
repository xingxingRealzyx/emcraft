import Foundation

struct HostError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

// Only the background worker touches Process. A cancellation belongs to one
// job even if it arrives while its input file is still being prepared.
@MainActor
final class SolverJob {
    let action: String
    let stop = DispatchSemaphore(value: 0)
    private(set) var cancelled = false

    init(action: String) { self.action = action }

    func cancel() {
        guard !cancelled else { return }
        cancelled = true
        stop.signal()
    }
}

enum Solver {
    static let simulations: Set<String> = ["solve", "fields", "settle", "settle-fields", "converge", "adaptive"]
    private static let retryPrefix = "EMCRAFT_RECHECK "
    private static let passPrefix = "EMCRAFT_ADAPTIVE "
    private static let progressPrefix = "EMCRAFT_PROGRESS "

    // Stdout and stderr go to independent files. Tail stderr on a separate
    // file descriptor and deliver only the latest *complete* progress line in
    // each update. Splitting on newline bytes protects partial UTF-8 writes.
    private static func progress(_ file: FileHandle, pending: inout Data, round: inout (Int, Int, Bool),
                                 notify: (Int, Int, Int, Int, Bool) -> Void) throws {
        guard let delta = try file.read(upToCount: 65536), !delta.isEmpty else { return }
        pending.append(delta)
        guard let end = pending.lastIndex(of: 10) else {
            if pending.count > 65536 { pending.removeAll() }
            return
        }
        let lines = String(decoding: pending[...end], as: UTF8.self)
        pending.removeSubrange(...end)
        var latest: (Int, Int)?
        for line in lines.split(separator: "\n") {
            let fields = line.split(separator: " ")
            guard fields.count == 3, let done = Int(fields[1]), let total = Int(fields[2]),
                  total > 0, done >= 0, done <= total else { continue }
            if line.hasPrefix(passPrefix) || line.hasPrefix(retryPrefix), done > 0, total <= 6 {
                round = (done, total, line.hasPrefix(retryPrefix))
                latest = (0, 1)
            } else if line.hasPrefix(progressPrefix) {
                latest = (done, total)
            }
        }
        if let (n, count) = latest { notify(n, count, round.0, round.1, round.2) }
    }

    static func run(_ action: String, project: String, executable: URL, stop: DispatchSemaphore,
                    boardReport: String? = nil, measurement: URL? = nil, fixture: URL? = nil,
                    notify: (Int, Int, Int, Int, Bool) -> Void) throws -> String {
        guard simulations.contains(action) || ["tune", "validate", "replane", "deembed", "fixture", "assess"].contains(action) else { throw HostError(tr("未知的仿真操作。", "Unknown simulation action.")) }
        let files = FileManager.default
        let dir = files.temporaryDirectory.appendingPathComponent("emcraft-\(UUID())")
        try files.createDirectory(at: dir, withIntermediateDirectories: false,
                                  attributes: [.posixPermissions: 0o700])
        defer { try? files.removeItem(at: dir) }
        let input = dir.appendingPathComponent("stdin")
        try Data(project.utf8).write(to: input)
        let out = dir.appendingPathComponent("stdout")
        let err = dir.appendingPathComponent("stderr")
        try Data().write(to: out)
        try Data().write(to: err)

        let process = Process()
        process.executableURL = executable
        process.currentDirectoryURL = dir
        if action == "assess" {
            guard let url = measurement else { throw HostError(tr("请选择板端对照。", "Select a board-plane reference.")) }
            let reference = dir.appendingPathComponent("reference")
            try Data(readText(url).utf8).write(to: reference)
            process.arguments = ["assess", "-", reference.path]
        } else if action == "deembed" || action == "fixture" {
            guard let url = measurement else { throw HostError(tr("请选择单端口 Touchstone 文件。", "Select a one-port Touchstone file.")) }
            let trace = dir.appendingPathComponent("measurement.s1p")
            try Data(readText(url).utf8).write(to: trace)
            if action == "fixture" {
                guard let fixture else { throw HostError(tr("请选择双端口夹具。", "Select a two-port fixture.")) }
                let network = dir.appendingPathComponent("fixture.s2p")
                try Data(readText(fixture).utf8).write(to: network)
                process.arguments = ["deembed-s2p", network.path, trace.path]
            } else {
                process.arguments = ["deembed", "-", trace.path]
            }
        } else if action == "replane" {
            guard let cached = boardReport else { return "null" }
            let report = dir.appendingPathComponent("board.json")
            try Data(cached.utf8).write(to: report)
            process.arguments = ["replane-cache", report.path, "-"]
        } else {
            process.arguments = [action, "-"]
        }
        process.standardInput = try FileHandle(forReadingFrom: input)
        process.standardOutput = try FileHandle(forWritingTo: out)
        process.standardError = try FileHandle(forWritingTo: err)
        let finished = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in finished.signal() }
        let log = try FileHandle(forReadingFrom: err)
        defer { try? log.close() }
        var pending = Data()
        var round = (1, 1, false)
        if stop.wait(timeout: .now()) == .success { throw CancellationError() }
        try process.run()
        let timeoutMinutes: Int
        switch action {
        case "adaptive": timeoutMinutes = 1440
        case "settle", "settle-fields", "converge": timeoutMinutes = 240
        case "solve", "fields": timeoutMinutes = 120
        default: timeoutMinutes = 30
        }
        let deadline = DispatchTime.now() + .seconds(timeoutMinutes * 60)
        do {
            while finished.wait(timeout: .now() + .milliseconds(100)) == .timedOut {
                if stop.wait(timeout: .now()) == .success { throw CancellationError() }
                if DispatchTime.now() >= deadline {
                    throw HostError(tr("仿真超过 \(timeoutMinutes) 分钟，请降低网格密度。", "Simulation exceeded \(timeoutMinutes) minutes. Reduce the mesh density."))
                }
                try progress(log, pending: &pending, round: &round, notify: notify)
            }
        } catch {
            if process.isRunning { process.terminate() }
            if finished.wait(timeout: .now() + 1) == .timedOut {
                if process.isRunning, process.processIdentifier > 0 {
                    kill(process.processIdentifier, SIGKILL)
                }
                finished.wait()
            }
            throw error
        }
        try progress(log, pending: &pending, round: &round, notify: notify)
        if process.terminationStatus != 0 {
            let reason = try readText(err, maxBytes: 512 * 1024)
                .split(separator: "\n")
                .filter { !$0.hasPrefix(progressPrefix) && !$0.hasPrefix(passPrefix) && !$0.hasPrefix(retryPrefix) }
                .joined(separator: "\n")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            throw HostError(reason.isEmpty ? tr("求解器异常退出，请检查工程参数。", "The solver stopped unexpectedly. Check the project parameters.") : reason)
        }
        return try readText(out, maxBytes: 64 * 1024 * 1024)
    }
}

func readText(_ url: URL, maxBytes: Int = 16 * 1024 * 1024) throws -> String {
    let props = try url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
    guard props.isRegularFile == true else { throw HostError(tr("请选择普通文件。", "Select a regular file.")) }
    guard (props.fileSize ?? 0) <= maxBytes else { throw HostError(tr("文件过大，无法打开。", "This file is too large to open.")) }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    let data = try file.read(upToCount: maxBytes + 1) ?? Data()
    guard data.count <= maxBytes else { throw HostError(tr("文件过大，无法打开。", "This file is too large to open.")) }
    guard let text = String(data: data, encoding: .utf8) else { throw HostError(tr("需要 UTF-8 文件。", "A UTF-8 file is required.")) }
    return text
}


// Avoid replacing the measurement, including alternate spellings and hard links.
func saveTrace(_ text: String, source: URL, destination: URL, fixture: URL? = nil) throws {
    for file in [source, fixture].compactMap({ $0 }) {
        try checkDestination(file, destination)
    }
    try text.write(to: destination, atomically: true, encoding: .utf8)
}

private func checkDestination(_ source: URL, _ destination: URL) throws {
    let samePath = source.resolvingSymlinksInPath() == destination.resolvingSymlinksInPath()
    let files = FileManager.default
    if samePath { throw HostError(tr("请另选文件名，保留原始输入数据。", "Choose a different filename to preserve the original input data.")) }
    if files.fileExists(atPath: destination.path) {
        let before = try files.attributesOfItem(atPath: source.path)
        let after = try files.attributesOfItem(atPath: destination.path)
        if (before[.systemNumber] as? NSNumber) == (after[.systemNumber] as? NSNumber),
           (before[.systemFileNumber] as? NSNumber) == (after[.systemFileNumber] as? NSNumber) {
            throw HostError(tr("请另选文件名，保留原始输入数据。", "Choose a different filename to preserve the original input data."))
        }
    }
}
