import Foundation

@main
struct Integration {
    static func require(_ condition: Bool, _ description: String) throws {
        if !condition { throw BackendError.invalid("Failed: " + description) }
        print("PASS  " + description)
    }

    static func main() async {
        let env = ProcessInfo.processInfo.environment
        guard let executable = env["EXUI_TEST_EXECUTABLE"], executable.hasSuffix("/exui"),
            let home = env["HOME"], home.hasPrefix("/private/tmp/exui-mac-"),
            env["EXUI_DATA_DIR"] == home + "/data", env["CODEX_HOME"] == home + "/codex",
            (env["EXUI_AGY_BIN"] == "" && env["EXUI_CODEX_BIN"]?.hasSuffix("/fake-claude") == true)
                || (env["EXUI_AGY_BIN"] == home + "/agy-fixture" && env["EXUI_CODEX_BIN"] == ""),
            FileManager.default.fileExists(atPath: home + "/data/control.sock")
        else {
            print("Use Scripts/fixture.py to run this probe.")
            exit(2)
        }
        let server = URL(filePath: executable)
        let api = Backend(launcher: Launcher(executable: server))
        let watchdog = Task {
            try await Task.sleep(for: .seconds(85))
            print("FAIL  Timed out waiting for an event.")
            exit(1)
        }
        do {
            if env["EXUI_CODEX_BIN"] == "" {
                try await exerciseAntigravity(api, folder: home + "/Atlas")
                try await checkTeamSharing(launcher: Launcher(executable: server), folder: home + "/Atlas")
                try await RewindFixture.exercise(api, folder: home + "/Cart")
                try await exerciseMemory(api, home: home)
            } else {
                try await exercise(api, folder: home + "/Atlas")
                try await exerciseStore(api, launcher: Launcher(executable: server), home: home)
                try await exerciseComparisons(api, home: URL(filePath: home))
                try await exercisePayload(api, folder: home + "/Atlas")
            }
            await api.shutdown()
            watchdog.cancel()
        } catch {
            print("FAIL  \(error.localizedDescription)")
            await api.shutdown()
            exit(1)
        }
    }

    static func exerciseMemory(_ api: Backend, home: String) async throws {
        let project = home + "/Cart"
        let source = URL(filePath: project).appending(path: "README.md")
        let original = try Data(contentsOf: source)
        let empty = try await api.projectMemory(in: project)
        let originalContext = empty.context(for: project)
        try require(empty.entries.isEmpty && !empty.shared, "New team memory starts local and empty")
        var draft = MemoryDraft(context: originalContext)
        draft.text = "Read the instructions before reviewing the sample notes."
        draft.source = "README.md"
        draft.includeSource = true
        let preview = try await api.previewSource(draft.anchor, in: originalContext)
        try require(Data(preview.contents.text.utf8) == original, "Preview matches the exact disposable source")
        draft.bind(preview)
        try require(draft.issue != nil, "Previewing source does not approve sharing its text")
        draft.approved = true
        try Data("The source changed.\n".utf8).write(to: source)
        do {
            _ = try await api.changeMemory(.save(draft), in: originalContext)
            throw BackendError.invalid("Rust accepted a source change after preview.")
        } catch BackendError.rejected(400, _, _) {
            print("PASS  Changed contents need a new source approval")
        }
        try original.write(to: source)
        let saved = try await api.changeMemory(.save(draft), in: originalContext)
        guard let entry = saved.entries.first else { throw BackendError.invalidResponse }
        try require(
            !saved.shared && entry.status == .current && entry.includeSource, "Approved source is still local")
        do {
            _ = try await api.changeMemory(.sharing(true), in: originalContext)
            throw BackendError.invalid("A superseded memory policy was accepted.")
        } catch BackendError.rejected(409, _, _) {
            print("PASS  An old memory revision cannot enable sharing")
        }
        let otherProject = try await api.projectMemory(in: home + "/Atlas")
        try require(
            otherProject.entries.isEmpty && !otherProject.shared && otherProject.scope != saved.scope,
            "A second project has its own memory and policy")
        do {
            _ = try await api.changeMemory(.sharing(true), in: empty.context(for: home + "/Atlas"))
            throw BackendError.invalid("Cross-project memory revision was accepted.")
        } catch BackendError.rejected(409, _, _) {
            print("PASS  Rust rejects the wrong checkout even at the same revision")
        }
        try Data("The source changed again.\n".utf8).write(to: source)
        let stale = try await api.projectMemory(in: project)
        try require(stale.entries.first?.status == .stale, "Changing the approved file marks the note stale")
        try original.write(to: source)
        let updated = try await api.projectMemory(in: project)
        var revision = MemoryDraft(context: updated.context(for: project), entry: entry)
        try require(
            revision.issue != nil && !revision.approved && revision.preview == nil,
            "Re-opening the editor requires fresh approval of source text")
        revision.includeSource = false
        revision.text = "The example is a disposable checkout."
        let edited = try await api.changeMemory(.save(revision), in: revision.context)
        try require(
            edited.entries.count == 1 && edited.entries.first?.id == entry.id && !edited.shared,
            "Editing replaces the original note without turning on sharing")
        // This isolated home uses only the local fixture. No turn runs with sharing enabled.
        let shared = try await api.changeMemory(.sharing(true), in: edited.context(for: project))
        let local = try await api.changeMemory(.sharing(false), in: shared.context(for: project))
        try require(shared.shared && !local.shared, "Sharing can be granted and revoked separately from editing")
        let cleared = try await api.changeMemory(.remove(entry.id), in: local.context(for: project))
        try require(
            cleared.entries.isEmpty && !cleared.shared && (try Data(contentsOf: source)) == original,
            "Removing an approved note leaves the source intact")
    }

    static func exerciseAntigravity(_ api: Backend, folder: String) async throws {
        _ = try await api.signIn()
        try await api.connect()
        try require(try await api.receive().type == "hello", "Antigravity-only worker connected")
        try require(try await api.models(project: nil).models.isEmpty, "no Codex models in the second fixture")
        let catalog = try await api.teams()
        let claude = "claude-opus-5-5-high"
        try require(
            Set(catalog.google.models.map(\.value)) == [catalog.neon, claude],
            "two local Antigravity models discovered")
        try await api.trustFolder(folder)
        let team = Team(lead: "neon", limit: 3, workspace: Team.Executor(model: catalog.neon))
        let roster = ModelRoster(teams: catalog, codex: nil)
        try require(
            roster.issue(team, manual: false) == nil && roster.available(claude),
            "native editor accepts the discovered lead and specialist")
        func request(_ session: String?, _ text: String, _ choice: Team) -> Submission {
            Submission(
                session: session, cwd: folder,
                draft: Draft(
                    text: text, options: Launch(permissionMode: "dontAsk"),
                    team: choice), priority: "next")
        }
        let id = try await api.send(request(nil, "Implement and validate the example", team)).sessionId
        try await api.subscribe(id, generation: 1)
        var state = Conversation(id: id)
        func read() async throws {
            let frame = try await api.receive()
            if state.ingest(frame, generation: 1) == .resync {
                throw BackendError.invalid("Lost Antigravity subscription.")
            }
            if let note = state.notice, !note.isEmpty { print("Fixture notice: \(note.prefix(160))") }
        }
        while state.team?["finishedAt"].int == nil || state.state != "idle" { try await read() }
        try require(
            state.team?["phase"].text == "complete" && state.team?["agents"].items.first?["model"].text == claude
                && state.team?["agents"].items.first?["used"] == .bool(true),
            "lead used the selected specialist's report")
        try require(
            state.mode == "dontAsk" && state.team?["answer"].text == "Neon reviewed the workspace result",
            "team report and permission mode retained")
        let page = try await api.history(id)
        let messages = page.records.compactMap(Message.init(record:))
        try require(
            messages.contains { $0.visibleText == "Neon reviewed the workspace result" },
            "saved team report decoded in conversation history")
        guard let report = messages.compactMap(\.review).first, let agent = report.assignments.first else {
            throw BackendError.invalid("No specialist report was recorded.")
        }
        try require(report.canRate(agent), "only a completed, identified assignment is eligible for feedback")
        let helpful = try await api.rate(id, report: report, agent: agent, helpful: true)
        var chat = Conversation(id: id)
        chat.merge(page, older: false)
        chat.applyReview(helpful)
        chat.merge(page, older: false)
        try require(
            chat.latest(report).assignments.first?["helpful"] == .bool(true),
            "a delayed history response cannot undo new feedback")
        let savedRating = try await api.history(id).records.compactMap(Message.init(record:)).compactMap(\.review)
            .first
        try require(savedRating?.assignments.first?["helpful"] == .bool(true), "Rust saved the specialist rating")
        guard let rated = helpful.assignments.first else { throw BackendError.invalidResponse }
        let cleared = try await api.rate(id, report: helpful, agent: rated, helpful: nil)
        try require(
            cleared.newer(than: helpful) && cleared.assignments.first?["helpful"] == .null,
            "removing feedback keeps the lead's report and advances its revision")
        _ = try await api.send(request(id, "Switch within this session", Team.direct(claude, effort: nil)))
        while !state.rows.contains(where: { $0.text.contains("agy-ok:\(claude)") }) || state.state != "idle" {
            try await read()
        }
        try require(
            try await api.sessions().filter { $0.id == id }.count == 1,
            "direct Claude switch retained the original Gemini-led session")
        let original = try await api.export(id)
        let child = try await api.fork(id, options: Launch(permissionMode: "dontAsk"))
        let inherited = try await api.history(child)
        try require(
            inherited.records.compactMap(Message.init(record:)).contains {
                $0.text.contains("Implement and validate the example")
            },
            "Rust standalone branch inherited the first request")
        try require(
            inherited.records.compactMap(Message.init(record:)).contains { $0.text.contains("agy-ok:\(claude)") },
            "Rust standalone branch inherited the last direct response")
        _ = try await api.send(request(child, "Question on the new branch only", Team.direct(claude, effort: nil)))
        try await api.subscribe(child, generation: 2)
        var forked = Conversation(id: child)
        while !forked.rows.contains(where: { $0.text.contains("Question on the new branch only") })
            || forked.state != "idle"
        {
            let frame = try await api.receive()
            if forked.ingest(frame, generation: 2) == .resync {
                throw BackendError.invalid("Lost branch subscription.")
            }
        }
        try require(
            try await api.export(child).markdown.contains("Question on the new branch only"),
            "branch persisted its new request")
        try require(
            try await api.export(id).markdown == original.markdown,
            "child request did not change the original transcript")
    }

    @MainActor static func checkTeamSharing(launcher: Launcher, folder: String) async throws {
        let store = WorkspaceStore(backend: Backend(launcher: launcher))
        func wait(_ description: String, until ready: () -> Bool) async throws {
            let end = ContinuousClock.now + .seconds(12)
            while !ready(), ContinuousClock.now < end {
                if let issue = store.error { throw BackendError.invalid(issue) }
                try await Task.sleep(for: .milliseconds(50))
            }
            try require(ready(), description)
        }
        do {
            store.start()
            try await wait("team editor connected to the isolated workspace") { store.online }
            store.chooseFolder(folder)
            let options = Launch(permissionMode: "dontAsk")
            let catalog = try await store.backend.teams()
            let direct = Team.direct("claude-opus-5-5-high", effort: nil)
            let shared = Team(
                lead: "neon", limit: 2, shareMentions: true, shareChanges: true,
                workspace: .init(model: catalog.neon))
            try await store.configure(options: options, team: direct, reviewing: store.reviewSettings())
            try await store.configure(options: options, team: shared, reviewing: store.reviewSettings())
            store.draft.text = "Review @README.md from this disposable folder"
            store.submit()
            try await wait("team with sharing enabled reached a final report") {
                store.route.id != nil && !store.submitting && store.conversation?.team?["finishedAt"].int != nil
            }
            guard let chat = store.route.id else { throw BackendError.invalidResponse }
            try require(
                store.conversation?.team?["phase"].text == "partial"
                    && store.conversation?.team?["warnings"].items.contains {
                        $0.text?.hasPrefix("Review evidence withheld") == true
                    } == true,
                "the partial report exposes Rust's warning when patch evidence is withheld")
            try require(
                store.conversation?.team?["sharedFiles"].items == [.string("README.md")],
                "the team received only the explicitly mentioned file")
            try require(
                store.draft.team == shared && store.draft.previousDirect == direct,
                "active team retains its choices and solo model")
            store.navigate(.home)
            try require(
                store.draft.team?.shareMentions == false && store.draft.team?.shareChanges == nil,
                "a new chat starts without sharing files or changes")
            let review = store.reviewSettings()
            try await store.configure(options: options, team: review.draft.previousDirect, reviewing: review)
            try require(store.draft.team == direct, "turning off the team returns to the selected solo model")
            store.navigate(.session(chat))
            try await wait("returning to the original chat keeps its own opt-ins") {
                store.conversation?.loaded == true && store.draft.team == shared
            }
            await store.shutdown()
        } catch {
            await store.shutdown()
            throw error
        }
    }

    static func exerciseComparisons(_ api: Backend, home: URL) async throws {
        let repo = home.appending(path: "Cart")
        let original = repo.appending(path: "README.md")
        let output = repo.appending(path: "fake-output.txt")
        let base = try Data(contentsOf: original)
        let item = Submission(
            session: nil, cwd: repo.path, draft: Draft(text: "Please write the patch", ways: 2), priority: "next")
        let checked = try await api.check(repo.path)
        try require(!checked.trusted, "trust for Atlas does not extend to Cart")
        try await api.trustFolder(checked.path)
        func ready(_ request: Submission) async throws -> AttemptGroup {
            let group = try await api.compare(request)
            let deadline = ContinuousClock.now + .seconds(12)
            while ContinuousClock.now < deadline {
                let state = try await api.comparison(group.id)
                let sessions = try await api.sessions()
                let ids = Set(state.attempts.map(\.sessionId))
                if state.canChoose && state.attempts.count == 2 && state.attempts.allSatisfy(\.reviewable)
                    && sessions.filter({ ids.contains($0.id) && !$0.active }).count == 2
                {
                    return state
                }
                try await Task.sleep(for: .milliseconds(175))
            }
            throw BackendError.invalid("The two attempts did not become ready.")
        }
        let group = try await ready(item)
        let copies = group.attempts.map { URL(filePath: $0.worktree).resolvingSymlinksInPath() }
        let worktreeRoot = home.appending(path: "data/worktrees").resolvingSymlinksInPath()
        try require(
            Set(copies).count == 2 && copies.allSatisfy { $0.path.hasPrefix(worktreeRoot.path + "/") },
            "two distinct Git worktrees inside the disposable home")
        try require(
            try await api.comparisons().contains { $0.id == group.id && $0.unfinished },
            "unfinished group recoverable from home")
        let first = try await api.diff(group.id, number: 1)
        let second = try await api.diff(group.id, number: 2)
        try require(
            first.revision == group.attempts[0].revision && second.revision == group.attempts[1].revision
                && first.diff != second.diff && second.diff.contains("Prefer the smallest change"),
            "two independently revisioned diffs")
        try require(
            !FileManager.default.fileExists(atPath: output.path), "both original patches isolated before keep")
        let copy = copies[1].appending(path: "fake-output.txt")
        let revised = try String(contentsOf: copy, encoding: .utf8).replacingOccurrences(
            of: "Please", with: "Kindly")
        try revised.write(to: copy, atomically: true, encoding: .utf8)
        do {
            try await api.finishComparison(group, action: .keep(number: 2, revision: second.revision))
            throw BackendError.invalid("Stale revision was applied.")
        } catch BackendError.rejected(409, "not_applied", _) {
            try require(
                !FileManager.default.fileExists(atPath: output.path),
                "same-length change after preview blocked by Rust")
        }
        let fresh = try await api.diff(group.id, number: 2)
        try require(
            fresh.revision != second.revision && fresh.diff.contains("Kindly"), "new revision available for review"
        )
        let refreshed = try await api.comparison(group.id)
        try require(
            !refreshed.stillMatches(group, for: .discard), "discard confirmation expires when a preview changes")
        try await api.finishComparison(refreshed, action: .keep(number: 2, revision: fresh.revision))
        let kept = try await api.comparison(group.id)
        try require(
            try String(contentsOf: output, encoding: .utf8) == revised && kept.status == "kept" && kept.kept == 2,
            "only the confirmed patch landed in the test working tree")
        try require(
            copies.allSatisfy { !FileManager.default.fileExists(atPath: $0.path) },
            "Rust removed both temporary worktrees")
        var comparing = item.draft
        comparing.options.permissionMode = Launch.fullAccess
        comparing.fullAccessLaunch = .init(session: nil, folder: repo.path, ways: 2, previousMode: "default")
        let extra = try await ready(Submission(session: nil, cwd: repo.path, draft: comparing, priority: "next"))
        for attempt in extra.attempts {
            try require(
                try await api.liveSettings(attempt.sessionId)?.permissionMode == "bypassPermissions",
                "Comparison session \(attempt.n) uses the reviewed Full access mode")
        }
        try await api.finishComparison(extra, action: .discard)
        let discarded = try await api.comparison(extra.id)
        try require(
            try discarded.status == "discarded" && String(contentsOf: output, encoding: .utf8) == revised
                && Data(contentsOf: original) == base,
            "discard preserved original checkout and previous uncommitted patch")
    }

    @MainActor
    static func exerciseStore(_ other: Backend, launcher: Launcher, home: String) async throws {
        let store = WorkspaceStore(backend: Backend(launcher: launcher))
        do {
            try await verifyStore(store, other: other)
            try await verifyFullAccess(store, other: other, folder: home + "/Full access")
            await store.shutdown()
            try require(
                try await other.identity().can.contains("read"),
                "closing one native client leaves the other signed in")
        } catch {
            await store.shutdown()
            throw error
        }
    }

    @MainActor
    static func verifyStore(_ store: WorkspaceStore, other: Backend) async throws {
        func wait(_ description: String, until complete: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(10)
            while !complete() && ContinuousClock.now < deadline {
                if let issue = store.error { throw BackendError.invalid(description + " — " + issue) }
                try await Task.sleep(for: .milliseconds(40))
            }
            try require(complete(), description)
        }
        store.start()
        try await wait("second client sees the same running session") { store.online && store.sessions.count == 1 }
        let id = store.sessions[0].id
        store.navigate(.session(id))
        try await wait("opened persisted history and live state together") {
            store.conversation?.live == true && store.conversation?.loaded == true && !store.historyLoading
        }
        let settings = Launch(permissionMode: "default", model: "fake-sonnet", effort: "high")
        try await store.configure(options: settings, team: nil, reviewing: store.reviewSettings())
        try await wait("live effort and model applied") {
            store.conversation?.effort == "high" && store.conversation?.model == settings.model
        }
        let stale = store.reviewSettings()
        try await other.control(id, "set_permission_mode", body: ["mode": .string("dontAsk")])
        do {
            try await store.configure(options: settings, team: nil, reviewing: stale)
            throw BackendError.invalid("A stale sheet overwrote the other client's permissions.")
        } catch BackendError.invalid(let problem) where problem.contains("settings changed") {
            try require(
                try await other.liveSettings(id)?.permissionMode == "dontAsk",
                "stale options cannot overwrite permissions set in another window")
        }
        try await wait("updated permissions reach the original window") {
            store.conversation?.mode == "dontAsk" && !store.awaitingSnapshot
        }
        try await store.configure(options: settings, team: nil, reviewing: store.reviewSettings())
        try await wait("fresh review accepts the new permission choice") { store.conversation?.mode == "default" }
        store.draft.text = "question"
        try await other.control(id, "set_model", body: ["model": .string("fake-other")])
        try await wait("other client's model change blocks stale send") {
            store.conversation?.model == "fake-other" && store.settingsIssue != nil && !store.canSend
        }
        try await store.configure(options: settings, team: nil, reviewing: store.reviewSettings())
        try await wait("reselecting the original model restores the requested effort") {
            store.conversation?.effort == "high" && store.conversation?.model == settings.model && store.canSend
        }
        store.submit()
        store.submit()
        try await wait("question delivered once despite duplicate submit") {
            store.conversation?.pending.first?.kind == "question" && !store.submitting
                && store.conversation?.rows.filter { $0.role == .user && $0.text == "question" }.count == 1
        }
        guard let question = store.conversation?.pending.first else { throw BackendError.invalidResponse }
        guard let path = store.folder else { throw BackendError.invalidResponse }
        var queued: [String] = []
        for n in 1...16 {
            let item = Submission(session: id, cwd: path, draft: Draft(text: "Queue check \(n)"), priority: "next")
            guard let uuid = try await other.send(item).messageUuid else { throw BackendError.invalidResponse }
            queued.append(uuid)
        }
        try await wait("all 16 messages reached the queue in order") {
            store.conversation?.queue.map(\.id) == queued && store.conversation?.queue.last?.state == "queued"
        }
        let removed = queued.remove(at: 8)
        try await other.control(id, "cancel_async_message", body: ["message_uuid": .string(removed)])
        try await wait("cancellation targets just the selected message, preserving the question and order") {
            store.conversation?.queue.map(\.id) == queued && store.conversation?.pending.first?.id == question.id
        }
        for uuid in queued {
            try await other.control(id, "cancel_async_message", body: ["message_uuid": .string(uuid)])
        }
        try await wait("cancelled backlog clears without submitting the question") {
            store.conversation?.queue.isEmpty == true && store.conversation?.pending.first?.id == question.id
        }
        store.draft.text = "Local queued message"
        store.submit()
        try await wait("a local prompt enters the live queue") {
            store.conversation?.queue.first?.state == "queued" && !store.submitting
        }
        guard let last = store.conversation?.queue.first else { throw BackendError.invalidResponse }
        store.perform {
            try await $0.control(id, "cancel_async_message", body: ["message_uuid": .string(last.id)])
        }
        try await wait("the same client observes cancellation and keeps an optional draft") {
            !store.acting && store.conversation?.queue.isEmpty == true && store.recoverable.first?.id == last.id
        }
        store.restore(last.id)
        try require(
            store.draft.text == "Local queued message", "cancellation can be undone without an automatic resend")
        store.draft.text = ""
        store.respond(to: question, allow: true, answers: ["Which color do you prefer?": .string("Blue")])
        try await wait("answer returned to the same question") {
            store.conversation?.pending.isEmpty == true && store.conversation?.state == "idle"
                && store.conversation?.rows.contains {
                    $0.role == .assistant && $0.text.contains("You picked \"Blue\"")
                } == true
        }
        let logo = try Data(contentsOf: URL(filePath: "macos/Resources/ExUI.png"))
        let picture = Picture(name: "ExUI.png", mediaType: "image/png", data: logo.base64EncodedString())
        let refused = "simulate refusal before echo"
        store.draft.text = refused
        store.draft.images = [picture]
        try require(store.canSend, "attachment and text ready")
        store.submit()
        try await wait("provider refusal before echo leaves a recoverable draft") {
            !store.submitting && !store.draft.hasContent && store.recoverable.count == 1
                && store.conversation?.refused.isEmpty == false
        }
        let uuid = store.recoverable[0].id
        store.draft.text = "I started another message"
        store.navigate(.board)
        store.navigate(.session(id))
        try await wait("recoverable draft survives a fresh subscription") {
            store.conversation?.refused.contains(uuid) == true && store.recoverable.first?.id == uuid
        }
        store.restore(uuid)
        try require(
            store.draft.text == "I started another message" && store.draft.images.isEmpty,
            "restore never overwrites a newer draft")
        store.draft.text = ""
        store.restore(uuid)
        try require(
            store.draft.text == refused && store.draft.images == [picture] && store.recoverable.isEmpty,
            "restored exact message and image without resending")
        let history = try await other.history(id)
        try require(
            !history.records.compactMap(Message.init(record:)).contains { $0.text == refused },
            "refused prompt never appeared in saved history")
        try await other.patch(id, changes: ["title": .string("C++ Atlas demo"), "pinned": .bool(true)])
        try require(
            try await other.sessions(search: "C++").contains {
                $0.id == id && $0.pinned && $0.title == "C++ Atlas demo"
            },
            "rename, pin and literal plus search round-trip")
        let exported = try await other.export(id)
        try require(
            exported.suggestedName.hasSuffix(".md") && exported.markdown.contains("Hello from the native client")
                && !exported.markdown.contains(refused), "Markdown export uses the saved conversation")
        guard let source = store.folder else { throw BackendError.invalidResponse }
        try await store.fork(id, folder: source, trustReviewed: false, options: Launch(permissionMode: "dontAsk"))
        guard let branch = store.route.id, branch != id else { throw BackendError.invalidResponse }
        // The Codex fixture uses a new empty transcript for --fork-session. The
        // standalone engine above exercises the inheritance and isolation contract.
        try await wait("native client selected a separate live branch") {
            store.conversation?.id == branch && store.conversation?.live == true
        }
        try require(
            store.draft.text.isEmpty && store.draft.images.isEmpty, "branch does not inherit unsent content")
        store.navigate(.session(id))
        try require(
            store.draft.text == refused && store.draft.images == [picture], "branch preserved the source draft")
        try require(
            try await other.export(id).markdown == exported.markdown, "branch preserved the source transcript")
        store.navigate(.session(branch))
        try await wait("reopening the branch keeps its reviewed permissions") {
            store.conversation?.loaded == true && store.draft.options.permissionMode == "dontAsk"
        }
    }

    static func exercise(_ api: Backend, folder: String) async throws {
        let account = try await api.signIn()
        try require(account.can.contains("chat") && !account.remote, "local authentication and capabilities")
        try await api.connect()
        try require(try await api.receive().type == "hello", "authenticated WebSocket hello")
        let checked = try await api.check(folder)
        try require(!checked.trusted && checked.path == folder, "canonical folder starts untrusted")
        func submission(_ id: String?, _ text: String) -> Submission {
            Submission(session: id, cwd: folder, draft: Draft(text: text), priority: "next")
        }
        let first = submission(nil, "Hello from the native client")
        do {
            _ = try await api.send(first)
            throw BackendError.invalid("The untrusted folder was accepted.")
        } catch BackendError.rejected(409, "untrusted_folder", _) {
            try require(try await api.sessions().isEmpty, "trust rejection creates no session")
        }
        try await api.trustFolder(folder)
        let id = try await api.send(first).sessionId
        var state = Conversation(id: id)
        var generation: Int64 = 1
        try await api.subscribe(id, generation: generation)
        var streamed = false
        func read() async throws {
            let frame = try await api.receive()
            let result = state.ingest(frame, generation: generation)
            if result == .resync { throw BackendError.invalid("Unexpected event gap.") }
            if !state.stream.isEmpty { streamed = true }
        }
        while state.state != "idle" || !state.rows.contains(where: { $0.role == .assistant }) { try await read() }
        try require(streamed, "received live text deltas")
        try require(
            state.rows.contains(where: { $0.text.contains("You said:") }), "received finalized assistant message")
        let second = submission(id, "permission")
        _ = try await api.send(second)
        while state.pending.isEmpty { try await read() }
        let request = state.pending[0]
        try require(request.toolName == "Write", "captured permission request")
        await api.disconnect()
        try await api.connect()
        try require(try await api.receive().type == "hello", "reconnected")
        generation += 1
        try await api.subscribe(id, generation: generation)
        state = Conversation(id: id)
        while state.epoch == nil { try await read() }
        try require(state.pending.first?.id == request.id, "snapshot recovered the exact pending request")
        try await api.answer(id, pending: request, allow: false)
        while state.state != "idle" || !state.pending.isEmpty
            || !state.rows.contains(where: { $0.text.contains("ok, skipped") })
        { try await read() }
        try require(
            state.rows.contains(where: { $0.text.contains("ok, skipped") }), "denial resolved through Rust")
        _ = try await api.send(submission(id, "slow"))
        while !state.stream.contains("Line 1") { try await read() }
        try await api.control(id, "interrupt")
        while state.state != "idle" { try await read() }
        try require(
            state.stream.isEmpty
                && !state.rows.contains(where: { $0.text.contains("Line 200 of a deliberately slow answer.") })
                && state.rows.contains(where: { $0.text.contains("[Request interrupted by user]") }),
            "turn interrupted without closing the service")
        var reopened = Conversation(id: id)
        for _ in 0..<30 {
            reopened.merge(try await api.history(id), older: false)
            if reopened.rows.contains(where: { $0.text.contains("ok, skipped") }) { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        try require(
            reopened.rows.filter { $0.role == .user && $0.text == first.draft.text }.count == 1,
            "original message persisted once")
        try require(
            reopened.rows.contains(where: { $0.text.contains("ok, skipped") }), "follow-up restored from history")
        try require(try await api.sessions().filter { $0.id == id }.count == 1, "one session in sidebar")
        try require(
            try await api.folders().contains(where: { $0.path == folder && $0.trusted }),
            "canonical trust recorded")
        try await exerciseControlCenter(api, folder: folder, session: id)
    }

    static func exercisePayload(_ api: Backend, folder: String) async throws {
        // Padding maximizes slash-heavy base64 in the JSON transport test. Pixel
        // decoding, sizing and conversion have their own ImageIO tests.
        var bytes = try Data(contentsOf: URL(filePath: "macos/Resources/ExUI.png"))
        guard bytes.count < Picture.maximumBytes else { throw BackendError.invalidResponse }
        bytes.append(Data(repeating: 255, count: Picture.maximumBytes - bytes.count))
        let data = bytes.base64EncodedString()
        let images = (1...Picture.maximumCount).map {
            Picture(name: "\($0).png", mediaType: "image/png", data: data)
        }
        let item = Submission(
            session: nil, cwd: folder, draft: Draft(text: "Check attachment capacity"), priority: "next")
        let id = try await api.send(item).sessionId
        try await api.subscribe(id, generation: 3)
        var chat = Conversation(id: id)
        func next() async throws {
            let frame = try await api.receive()
            if chat.ingest(frame, generation: 3) == .resync {
                throw BackendError.invalid("Gap while receiving images.")
            }
        }
        while chat.state != "idle" || !chat.rows.contains(where: { $0.role == .assistant }) { try await next() }
        let bulk = Submission(
            session: id, cwd: folder, draft: Draft(text: "Ten images", images: images), priority: "next")
        let started = try await api.send(bulk)
        try require(
            started.messageUuid == bulk.id.uuidString, "Rust accepted ten 5 MiB image payloads in one request")
        while !chat.rows.contains(where: { $0.role == .user && $0.text == bulk.draft.text }) { try await next() }
        let row = chat.rows.first { $0.role == .user && $0.text == bulk.draft.text }
        try require(
            row?.pictures.count == images.count && row?.pictures.allSatisfy { $0.data == data } == true,
            "WebSocket delivered all ten payloads byte for byte")
        while chat.state != "idle" { try await next() }
        try require(
            chat.rows.contains { $0.role == .assistant && $0.text.contains("Ten images") },
            "the provider replied and streaming continued after the large frame")
    }

    static func exerciseControlCenter(_ api: Backend, folder: String, session: String) async throws {
        let git = try await api.gitStatus(folder)
        try require(git.isRepo && git.branch?.isEmpty == false, "Rust returns the current Git branch")
        let files = try await api.suggestions("readme", in: folder)
        try require(files.contains(where: { $0.path == "README.md" && !$0.isDir }), "workspace file suggestions")
        for pane in [
            ControlPane.models, .permissions, .memory, .agents, .skills, .hooks, .mcp, .plugins,
            .background, .usage, .devices, .account,
        ] {
            let page = try await api.controlPage(pane, project: folder)
            let valid: Bool
            switch pane {
            case .models: valid = page.entries.contains { $0.detail.contains("gpt-") }
            case .permissions: valid = page.entries.count == 2
            case .memory:
                let file = folder + "/AGENTS.md"
                let contents = try await api.resource(file)
                valid =
                    page.entries.contains { $0.resource == file }
                    && contents.content == "Local fixture instructions.\n"
            case .background: valid = page.entries.contains { $0.session == session }
            case .devices: valid = page.entries.contains { $0.title == "ExUI for Mac" && $0.value == "Local" }
            case .account: valid = page.entries.first?.title == "Codex"
            default: valid = page.entries.allSatisfy { !$0.title.isEmpty }
            }
            try require(valid, "Control Center response decoded · \(pane.rawValue)")
        }
    }
}
