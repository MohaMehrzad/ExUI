import Foundation

extension Integration {
    @MainActor
    static func verifyFullAccess(_ store: WorkspaceStore, other: Backend, folder: String) async throws {
        func wait(_ label: String, until complete: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(10)
            while !complete() && ContinuousClock.now < deadline {
                if let error = store.error { throw BackendError.invalid(label + " — " + error) }
                try await Task.sleep(for: .milliseconds(35))
            }
            try require(complete(), label)
        }
        func choose(_ mode: String, confirmed: Bool = false) async throws {
            let review = store.reviewSettings()
            var options = review.draft.options
            options.permissionMode = mode
            try await store.configure(
                options: options, team: nil, reviewing: review, confirmedFullAccess: confirmed)
        }

        try FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: false)
        store.navigate(.home)
        store.draft.text = "Check the project"
        do {
            try await choose(Launch.fullAccess)
            throw BackendError.invalidResponse
        } catch BackendError.invalid(let message) where message.contains("Confirm Full access") {
            try require(!store.draft.options.usesFullAccess, "An unconfirmed selection cannot enable Full access")
        }
        try await choose(Launch.fullAccess, confirmed: true)
        store.chooseFolder(folder)
        try require(store.canSend && store.hasPendingFullAccess, "First folder binds the reviewed new session")
        store.submit()
        try await wait("Full access still requires separate folder trust") {
            store.trust?.cwd == folder && !store.submitting
        }
        store.resolveTrust(allow: false)
        let afterCancel = try await other.sessions()
        try require(
            !store.hasPendingFullAccess && store.draft.hasContent && !afterCancel.contains { $0.cwd == folder },
            "Cancelling trust preserves the text without launching or retaining Full access")
        try await choose(Launch.fullAccess, confirmed: true)
        try await choose(Launch.fullAccess)
        store.submit()
        try await wait("Reviewing the same draft preserves its one-time choice") {
            store.trust?.cwd == folder && !store.submitting
        }
        store.resolveTrust(allow: true)
        try await wait("The new session reports Full access over the socket") {
            store.conversation?.mode == Launch.fullAccess && store.conversation?.state == "idle"
                && store.conversation?.loaded == true && !store.submitting && !store.awaitingSnapshot
                && store.conversation?.rows.contains { $0.role == .assistant } == true
        }
        guard let id = store.route.id, let original = try await other.liveSettings(id) else {
            throw BackendError.invalidResponse
        }
        try require(
            original.permissionMode == "bypassPermissions" && store.draft.fullAccessLaunch == nil,
            "A second client confirms Full access and no pending grant remains")
        try await choose("dontAsk")
        try await wait("A live downgrade reaches the same session") {
            store.conversation?.mode == "dontAsk" && store.settingsIssue == nil
        }
        let stale = store.reviewSettings()
        try await other.control(id, "set_permission_mode", body: ["mode": .string("default")])
        try await wait("An external change supersedes the permissions sheet") {
            store.conversation?.mode == "default"
        }
        do {
            try await store.configure(
                options: Launch(permissionMode: Launch.fullAccess), team: nil, reviewing: stale,
                confirmedFullAccess: true)
            throw BackendError.invalidResponse
        } catch BackendError.invalid(let message) where message.contains("settings changed") {
            try require(
                try await other.liveSettings(id)?.permissionMode == "default",
                "Confirmation for a stale mode cannot elevate a running session")
        }
        try await choose(Launch.fullAccess, confirmed: true)
        try await wait("The existing process switches to Full access") {
            store.conversation?.mode == Launch.fullAccess && store.settingsIssue == nil
        }
        let live = try await other.liveSettings(id)
        try require(
            live?.startedAt == original.startedAt && live?.model == original.model
                && live?.effort == original.effort && live?.permissionMode == "bypassPermissions",
            "A permissions-only change preserved process, model and reasoning effort")

        try await other.stopSession(id, epoch: original.startedAt)
        try await wait("An exited session cannot reuse its previous Full access") {
            store.conversation?.live == false && store.session?.live == nil && store.settingsIssue != nil
                && store.reviewSettings().draft.options.permissionMode == "dontAsk"
        }
        store.draft.text = "Continue in this session"
        try require(!store.canSend, "An old Full access selection blocks unreviewed resume")
        try await choose(Launch.fullAccess, confirmed: true)
        try require(store.canSend && store.hasPendingFullAccess, "Confirmation covers this resume only")
        store.submit()
        try await wait("Full access resume starts a new process for the same conversation") {
            store.conversation?.id == id && store.conversation?.mode == Launch.fullAccess
                && store.conversation?.state == "idle" && store.conversation?.epoch != original.startedAt
                && store.conversation?.rows.contains { $0.text.contains("Continue in this session") } == true
                && !store.submitting && !store.awaitingSnapshot
        }
        let elevated = Launch(permissionMode: Launch.fullAccess)
        do {
            try await store.fork(id, folder: folder, trustReviewed: false, options: elevated)
            throw BackendError.invalidResponse
        } catch BackendError.invalid(let message) where message.contains("Confirm Full access") {
            try require(store.route.id == id, "A branch cannot inherit Full access without confirmation")
        }
        try await store.fork(
            id, folder: folder, trustReviewed: false, options: elevated, confirmedFullAccess: true)
        // The fixture provider first identifies its launch mode in the init event of its first turn.
        store.draft.text = "Check just the branch"
        try await wait("The newly created branch accepts its first message") {
            store.route.id != id && store.parentSession == id && store.canSend
        }
        try require(
            store.reviewSettings().draft.options.usesFullAccess,
            "Branch options retain the chosen mode while waiting for the first provider event")
        store.submit()
        try await wait("A separately confirmed branch reports Full access") {
            store.conversation?.state == "idle" && store.conversation?.mode == Launch.fullAccess
                && store.conversation?.rows.contains { $0.text.contains("Check just the branch") } == true
        }
        guard let child = store.route.id else { throw BackendError.invalidResponse }
        try require(
            try await other.liveSettings(child)?.permissionMode == "bypassPermissions",
            "Rust verified the child process's own launch mode")
        store.navigate(.session(id))
        try await wait("The source is still live after branching") {
            store.conversation?.live == true && store.conversation?.loaded == true && !store.awaitingSnapshot
        }
        try await store.fork(
            id, folder: folder, trustReviewed: false, options: elevated, confirmedFullAccess: true)
        try await wait("A second branch is ready before its first turn") {
            store.conversation?.live == true && !store.awaitingSnapshot && store.conversation?.loaded == true
        }
        try await choose("dontAsk")
        try await wait("An explicit downgrade reaches an uninitialized branch before its first message") {
            store.conversation?.mode == "dontAsk"
        }
        store.navigate(.home)
        try require(
            store.draft.options.permissionMode == "default" && !store.hasPendingFullAccess,
            "An unrelated new session keeps the original workspace default")
    }
}
