import Foundation

@main
struct CodexCheck {
    @MainActor static func main() async {
        let env = ProcessInfo.processInfo.environment
        guard let home = env["HOME"], home.hasPrefix("/private/tmp/exui-native-"),
            let bin = env["EXUI_TEST_EXECUTABLE"], bin.hasSuffix("/exui"),
            env["EXUI_DATA_DIR"] == home + "/data", env["CODEX_HOME"] == home + "/codex",
            env["EXUI_AGY_BIN"] == home + "/agy.mjs",
            FileManager.default.fileExists(atPath: home + "/data/control.sock"),
            let config = try? String(contentsOfFile: home + "/codex/config.toml", encoding: .utf8),
            config.contains("http://127.0.0.1:"), config.contains("model_provider = \"exui_test\"")
        else {
            print("Use Scripts/check-codex.py.")
            exit(2)
        }
        let store = WorkspaceStore(backend: Backend(launcher: Launcher(executable: URL(filePath: bin))))
        do {
            try await run(store, path: home + "/project")
            await store.shutdown()
        } catch {
            print("FAIL  \(error.localizedDescription)")
            await store.shutdown()
            exit(1)
        }
    }

    @MainActor static func run(_ store: WorkspaceStore, path: String) async throws {
        func check(_ success: Bool, _ label: String) throws {
            if !success { throw BackendError.invalid(label) }
            print("PASS  \(label)")
        }
        func wait(_ label: String, until done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(22)
            while !done(), ContinuousClock.now < deadline {
                if let error = store.error { throw BackendError.invalid(label + " — " + error) }
                if case .failed(let error) = store.connection { throw BackendError.invalid(error) }
                try await Task.sleep(for: .milliseconds(25))
            }
            try check(done(), label)
        }
        let parentPrompt = "EXUI-TEAM-SOLOFIRST previousDirectTurn"
        let childPrompt = "EXUI-TEAM-SOLOSECOND"
        let reply = "local direct reply for SOLOFIRST"
        store.start()
        try await wait("Native client authenticated to the isolated Codex server") { store.online }
        store.chooseFolder(path)
        store.draft.text = parentPrompt
        store.draft.options.permissionMode = "dontAsk"
        store.submit()
        try await wait("The new project requires explicit folder trust") {
            store.trust?.cwd == path && !store.submitting
        }
        store.resolveTrust(allow: true)
        try await wait("Installed Codex streamed the fixture response through the Rust session") {
            store.conversation?.state == "idle"
                && store.conversation?.rows.contains(where: { $0.role == .assistant && $0.text.contains(reply) })
                    == true
        }
        guard let parent = store.route.id else { throw BackendError.invalidResponse }
        let original = try await store.backend.export(parent)
        try check(
            original.markdown.contains(parentPrompt) && original.markdown.contains(reply),
            "Parent transcript saved")
        try await store.fork(
            parent, folder: path, trustReviewed: false, options: Launch(permissionMode: "dontAsk"))
        guard let child = store.route.id, child != parent else { throw BackendError.invalidResponse }
        try await wait("Codex thread fork is live and links to its original") {
            guard let chat = store.conversation else { return false }
            return chat.id == child && chat.live && chat.state == "idle" && store.parentSession == parent
        }
        store.draft.text = childPrompt
        try check(store.canSend, "Child ready for a new turn")
        store.submit()
        try await wait("Second turn finished on the new thread") {
            store.conversation?.rows.contains {
                $0.role == .assistant && $0.text.contains("local direct reply for SOLOSECOND")
            } == true && store.conversation?.state == "idle"
        }
        guard let epoch = store.conversation?.epoch else { throw BackendError.invalidResponse }
        var writable = store.draft.options
        writable.permissionMode = Launch.fullAccess
        try await store.configure(
            options: writable, team: nil, reviewing: store.reviewSettings(), confirmedFullAccess: true)
        try await wait("The running Codex branch reports Full access after confirmation") {
            store.conversation?.mode == Launch.fullAccess && store.settingsIssue == nil
        }
        let elevated = try await store.backend.liveSettings(child)
        try check(
            elevated?.startedAt == epoch && elevated?.permissionMode == "bypassPermissions",
            "Rust confirms Full access on the same Codex process without submitting a turn")
        writable.permissionMode = "default"
        try await store.configure(options: writable, team: nil, reviewing: store.reviewSettings())
        try await wait("The branch adopted the explicitly chosen workspace permission") {
            store.conversation?.mode == "default" && store.settingsIssue == nil
        }
        try await store.backend.control(child, "set_permission_mode", body: ["mode": .string("dontAsk")])
        try await wait("An external downgrade requires review") { store.settingsIssue != nil }
        try await store.backend.stopSession(child, epoch: epoch)
        try await wait("The isolated Codex process stopped with its draft protected") {
            store.conversation?.live == false && store.settingsIssue != nil
        }
        store.navigate(.board)
        store.navigate(.session(child))
        store.draft.text = "EXUI-TEAM-BRANCHPROBE"
        try check(
            !store.canSend && store.awaitingSnapshot,
            "A new subscription blocks send until Rust confirms its state")
        try await wait("The permission change survives navigation and process exit") {
            store.conversation?.loaded == true && !store.awaitingSnapshot && store.settingsIssue != nil
                && !store.canSend
        }
        let review = store.reviewSettings()
        try check(
            review.draft.options.permissionMode == "dontAsk", "A stopped branch offers read-only permissions")
        try await store.configure(options: review.draft.options, team: nil, reviewing: review)
        try await wait("Fresh read-only approval allows resuming") { store.canSend }
        store.submit()
        try await wait("Context probe completed on the branch") {
            store.conversation?.rows.contains { $0.text.contains("local direct reply for BRANCHPROBE") } == true
                && store.conversation?.state == "idle"
        }
        try check(
            store.conversation?.mode == "dontAsk" && store.conversation?.epoch != epoch,
            "The new Codex process resumed without restoring previous write access")
        let after = try await store.backend.export(child)
        try check(
            after.markdown.contains(childPrompt) && after.markdown.contains("EXUI-TEAM-BRANCHPROBE"),
            "Child export contains both branch requests")
        try check(
            try await store.backend.sessions().contains { $0.id == child && $0.forkedFrom == parent },
            "Rust indexed the parent link for reopening later")
        try check(
            try await store.backend.export(parent).markdown == original.markdown, "Codex parent export unchanged")
    }
}
