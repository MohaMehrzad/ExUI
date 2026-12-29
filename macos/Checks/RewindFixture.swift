import Foundation

enum RewindFixture {
    static let title = "Local file review"
    static let prompt = "Write two sample notes"
    static let names = ["agy-note.txt", "second-agy.txt"]

    static func verifyFiles(_ folder: String, restored: Bool) throws {
        let base = URL(filePath: folder)
        guard folder.hasPrefix("/private/tmp/exui-mac-"),
            try String(contentsOf: base.appending(path: "README.md"), encoding: .utf8)
                == "Disposable native ExUI test project\n"
        else { throw BackendError.invalid("The original test checkout changed.") }
        for (path, expected) in zip(names, ["from-agy\n", "second\n"]) {
            let url = base.appending(path: path)
            if restored {
                guard !FileManager.default.fileExists(atPath: url.path) else {
                    throw BackendError.invalid("The test file was not restored.")
                }
            } else {
                guard try String(contentsOf: url, encoding: .utf8) == expected else {
                    throw BackendError.invalid("Missing fixture writes.")
                }
            }
        }
    }

    static func prepare(_ api: Backend, folder: String) async throws -> RewindPlan {
        let env = ProcessInfo.processInfo.environment
        guard let home = env["HOME"], home.hasPrefix("/private/tmp/exui-mac-"), folder == home + "/Cart",
            env["EXUI_AGY_BIN"] == home + "/agy-fixture", env["EXUI_CODEX_BIN"] == "",
            try await api.identity().can.contains("discard")
        else { throw BackendError.invalid("Expected a private file fixture.") }
        try await api.trustFolder(folder)
        try Data().write(
            to: URL(filePath: folder).appending(path: "write-two-and-wait"), options: .withoutOverwriting)
        let team = Team.direct(try await api.teams().neon, effort: nil)
        let item = Submission(session: nil, cwd: folder, draft: Draft(text: prompt, team: team), priority: "next")
        let id = try await api.send(item).sessionId
        try await api.patch(id, changes: ["title": .string(title)])
        for _ in 0..<100 {
            if names.allSatisfy({ FileManager.default.fileExists(atPath: folder + "/" + $0) }) {
                let messages = try await api.history(id).records.compactMap(Message.init(record:))
                if messages.filter({ $0.heading == "Tool output" }).count == 2 { break }
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        try verifyFiles(folder, restored: false)
        try await api.control(id, "interrupt")
        for _ in 0..<100 {
            if let live = try await api.liveSettings(id), live.state == "idle" {
                let rows = try await api.history(id).records.compactMap(Message.init(record:))
                let changes = SessionChanges(rows: rows)
                let paths = changes.files.map { $0.displayPath(in: folder) }
                guard paths == names, changes.turns.count == 1, let turn = changes.turns.first,
                    turn.label == prompt
                else {
                    throw BackendError.invalid("The two completed edits were not linked to their prompt.")
                }
                let plan = try await api.previewRewind(
                    RewindTarget(session: id, epoch: live.startedAt, turn: turn))
                guard plan.files == names, plan.insertions == 0, plan.deletions == 2 else {
                    throw BackendError.invalid("Inconsistent checkpoint preview.")
                }
                try verifyFiles(folder, restored: false)
                print("PASS  Two completed edits match Rust’s preview and both files still exist")
                return plan
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw BackendError.invalid("The test writer did not settle.")
    }

    static func verify(_ api: Backend, folder: String) async throws {
        try verifyFiles(folder, restored: true)
        let sessions = try await api.sessions()
        guard let session = sessions.first(where: { $0.cwd == folder && $0.name == title }) else {
            throw BackendError.invalid("The session is missing after restoring files.")
        }
        let rows = try await api.history(session.id).records.compactMap(Message.init(record:))
        let changes = SessionChanges(rows: rows)
        guard changes.files.count == 2, changes.turns.map(\.label) == [prompt] else {
            throw BackendError.invalid("Rewinding files changed the conversation.")
        }
        print("PASS  Only the two reviewed files were removed, the original file and conversation survived")
    }

    static func exercise(_ api: Backend, folder: String) async throws {
        let plan = try await prepare(api, folder: folder)
        let wrong = RewindTarget(
            session: plan.target.session, epoch: plan.target.epoch - 1, turn: plan.target.turn)
        do {
            _ = try await api.previewRewind(wrong)
            throw BackendError.invalidResponse
        } catch BackendError.invalid {
            print("PASS  Replaced process rejected before preview")
        }
        let file = URL(filePath: folder).appending(path: names[0])
        let original = try Data(contentsOf: file)
        let edited = Data("modified by another client\n".utf8)
        try edited.write(to: file)
        var refused = false
        do { try await api.rewind(plan) } catch BackendError.rejected { refused = true } catch BackendError.invalid
        { refused = true }
        guard refused, try Data(contentsOf: file) == edited,
            try String(contentsOfFile: folder + "/" + names[1], encoding: .utf8) == "second\n"
        else {
            throw BackendError.invalid("The stale preview did not protect the local edit.")
        }
        print("PASS  Later user edits block the entire rewind")
        try original.write(to: file)
        let current = try await api.previewRewind(plan.target)
        try await api.rewind(current)
        try await verify(api, folder: folder)
        do {
            _ = try await api.previewRewind(plan.target)
        } catch BackendError.rejected {
            print("PASS  Consumed checkpoint cannot be applied twice")
            return
        } catch BackendError.invalid {
            print("PASS  Consumed checkpoint cannot be applied twice")
            return
        }
        throw BackendError.invalid("The checkpoint is still actionable.")
    }
}
