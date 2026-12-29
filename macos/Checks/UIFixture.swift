import Foundation

/// Inspect the server independently of XCUITest and its application process.
@main
struct UIFixture {
    static func main() async {
        let env = ProcessInfo.processInfo.environment
        guard let executable = env["EXUI_TEST_EXECUTABLE"], executable.hasSuffix("/exui"),
            let home = env["HOME"], home.hasPrefix("/private/tmp/exui-mac-"),
            env["EXUI_DATA_DIR"] == home + "/data", env["CODEX_HOME"] == home + "/codex",
            env["EXUI_CODEX_BIN"]?.hasSuffix("/fake-claude") == true
                || (env["EXUI_AGY_BIN"] == home + "/agy-fixture" && env["EXUI_CODEX_BIN"] == ""),
            FileManager.default.fileExists(atPath: home + "/data/control.sock"),
            CommandLine.arguments.count == 2
        else { exit(2) }
        let api = Backend(launcher: Launcher(executable: URL(filePath: executable)))
        do {
            _ = try await api.signIn()
            let prepare = CommandLine.arguments[1] == "prepare"
            if env["EXUI_TEST_MEMORY"] == "1" && !prepare {
                let memory = try await api.projectMemory(in: home + "/Atlas")
                guard memory.revision == 1, !memory.chatgpt, !memory.antigravity,
                    memory.entries.count == 1, let note = memory.entries.first,
                    note.status == .current, note.includeSource, note.anchor == "README.md",
                    note.text == "Follow the review procedure."
                else { throw BackendError.invalid("Expected one local note with the approved source.") }
                print("PASS  Rust saved exactly one reviewed note and both sharing switches stayed off")
            } else if env["EXUI_TEST_REWIND"] == "1" {
                if prepare {
                    _ = try await RewindFixture.prepare(api, folder: home + "/Cart")
                } else {
                    try await RewindFixture.verify(api, folder: home + "/Cart")
                }
            } else if env["EXUI_CODEX_BIN"] == "" {
                try await teamReport(api, folder: home + "/Atlas", prepare: prepare)
            } else {
                try await queue(api, folder: home + "/Atlas", prepare: prepare)
            }
            await api.shutdown()
        } catch {
            print("FAIL  \(error.localizedDescription)")
            await api.shutdown()
            exit(1)
        }
    }

    static func teamReport(_ api: Backend, folder: String, prepare: Bool) async throws {
        let id: String
        if prepare {
            guard try await api.sessions().isEmpty else {
                throw BackendError.invalid("Expected an empty fixture.")
            }
            try await api.trustFolder(folder)
            let team = Team(
                lead: "neon", limit: 2, shareMentions: true, shareChanges: true,
                workspace: .init(model: try await api.teams().neon))
            let draft = Draft(
                text: "Review @README.md from this disposable folder",
                options: Launch(permissionMode: "dontAsk"), team: team)
            id = try await api.send(Submission(session: nil, cwd: folder, draft: draft, priority: "next"))
                .sessionId
            try await api.patch(id, changes: ["title": .string("Specialist review")])
            for _ in 0..<80 {
                let rows = try await api.history(id).records.compactMap(Message.init(record:))
                if rows.contains(where: { $0.review?.finished == true }) { break }
                try await Task.sleep(for: .milliseconds(150))
            }
        } else {
            let sessions = try await api.sessions()
            guard sessions.count == 1, let session = sessions.first, session.cwd == folder else {
                throw BackendError.invalid("The report test changed sessions.")
            }
            id = session.id
        }
        let history = try await api.history(id)
        guard let report = history.records.compactMap(Message.init(record:)).compactMap(\.review).first,
            report.finished, report.files == ["README.md"], report.phase == "Partial result",
            report.assignments.first?["helpful"] == (prepare ? .null : .bool(true))
        else {
            throw BackendError.invalid("Expected a partial review with the correct saved feedback.")
        }
        print(
            "PASS  Rust returned the expected team report and feedback \(prepare ? "before" : "after") the UI test"
        )
    }

    static func queue(_ api: Backend, folder: String, prepare: Bool) async throws {
        struct Detail: Decodable { let snapshot: Snapshot }
        let id: String
        if prepare {
            guard try await api.sessions().isEmpty else {
                throw BackendError.invalid("Expected an empty fixture.")
            }
            try await api.trustFolder(folder)
            let item = Submission(session: nil, cwd: folder, draft: Draft(text: "question"), priority: "next")
            id = try await api.send(item).sessionId
            try await api.patch(id, changes: ["title": .string("Queue exercise")])
            for _ in 0..<60 {
                let detail: Detail = try await api.read("sessions/" + id)
                if !detail.snapshot.pending.isEmpty { break }
                try await Task.sleep(for: .milliseconds(100))
            }
            for n in 1...5 {
                let next = Submission(session: id, cwd: folder, draft: Draft(text: "Check \(n)"), priority: "next")
                _ = try await api.send(next)
            }
        } else {
            let sessions = try await api.sessions()
            guard sessions.count == 1, let session = sessions.first, session.cwd == folder else {
                throw BackendError.invalid("The queue test changed sessions.")
            }
            id = session.id
        }
        let detail: Detail = try await api.read("sessions/" + id)
        let items = detail.snapshot.queue.map(\.preview)
        guard items == (1...5).map({ "Check \($0)" }), detail.snapshot.pending.first?.kind == "question"
        else { throw BackendError.invalid("Unexpected queue in fixture. Found \(items)") }
        print(
            "PASS  Rust retained the question and five messages in order \(prepare ? "before" : "after") the UI test"
        )
    }
}
