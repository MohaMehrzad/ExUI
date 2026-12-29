import Darwin
import Foundation
import Observation

enum Destination: Equatable {
    case home, board, archive, control
    case session(String)
    case comparison(String)
    var id: String? {
        if case .session(let id) = self { return id }
        return nil
    }
}

enum Connection: Equatable {
    case starting, ready, reconnecting
    case failed(String)
    var label: String {
        switch self {
        case .starting: "Connecting"
        case .ready: "Connected"
        case .reconnecting: "Reconnecting"
        case .failed: "Disconnected"
        }
    }
}

struct SettingsReview: Identifiable {
    let id = UUID()
    let generation: Int64
    let destination: Destination
    let folder: String?
    let epoch: Int64?
    let model, mode, effort: String?
    let draft: Draft

    func matches(_ live: Backend.LiveSettings?) -> Bool {
        if let live {
            return destination.id == live.sessionId && epoch == live.startedAt && model == live.model
                && mode == live.permissionMode && effort == live.effort
        }
        return epoch == nil
    }
}

@Observable @MainActor
final class WorkspaceStore {
    let backend: Backend
    private(set) var connection = Connection.starting
    private(set) var account: Identity?
    private(set) var route = Destination.home
    private(set) var sessions: [Session] = []
    private(set) var archived: [Session] = []
    private(set) var folders: [Workspace] = []
    private(set) var usage: Usage?
    private(set) var usageIssue: String?
    private(set) var listing = true
    private(set) var historyLoading = false
    private(set) var conversation: Conversation?
    private(set) var submitting = false
    private var imageImport: UUID?
    var importingImages: Bool { imageImport != nil }
    private(set) var acting = false
    private(set) var trust: Submission?
    private(set) var workingFolder: String?
    private(set) var catalog: ModelCatalog?
    private(set) var teams: TeamCatalog?
    private(set) var modelIssue: String?
    private(set) var teamIssue: String?
    private(set) var loadingModels = false
    private(set) var loadingTeams = false
    private(set) var comparisons: [AttemptGroup] = []
    private(set) var comparisonsIssue: String?
    private(set) var comparisonRevision = 0
    var error: String?
    var sidebar = true
    var searchOpen = false
    var guideOpen = false
    var focusRequest = 0
    private var drafts: [String: Draft] = [:]
    private var parents: [String: String] = [:]
    private struct Delivery {
        let draft: Draft
        var waitingForEcho = true
    }
    private var deliveries: [String: [String: Delivery]] = [:]
    private var customized = Set<String>()
    private var permissionReview = Set<String>()
    private(set) var awaitingSnapshot = false
    private var refreshAfterPage = false
    private var live: [String: LiveStatus] = [:]
    private var generation: Int64 = 0
    private var lifecycle = 0
    private var revision = 0
    private var usageRevision = 0
    private var lastReply = ContinuousClock.now
    private var closing = false
    @ObservationIgnored private var serviceTask: Task<Void, Never>?
    @ObservationIgnored private var heartbeat: Task<Void, Never>?
    @ObservationIgnored private var indexTask: Task<Void, Never>?
    @ObservationIgnored private var historyTask: Task<Void, Never>?
    @ObservationIgnored private var catalogTask: Task<Void, Never>?
    @ObservationIgnored private var teamTask: Task<Void, Never>?
    @ObservationIgnored private var usageTask: Task<Void, Never>?
    @ObservationIgnored private var comparisonTask: Task<Void, Never>?

    init(backend: Backend) { self.backend = backend }

    var online: Bool { connection == .ready }
    var canAllowFullAccess: Bool { account?.canAllowFullAccess == true }
    var hasPendingFullAccess: Bool {
        conversation?.live != true && draft.approvedFullAccess(session: route.id, folder: folder)
    }
    func status(of id: String) -> LiveStatus? { live[id] }
    var session: Session? { sessions.first { $0.id == route.id } ?? archived.first { $0.id == route.id } }
    var folder: String? { route.id == nil ? workingFolder : conversation?.folder ?? session?.cwd }
    var parentSession: String? {
        guard let id = route.id, let source = parents[id] ?? session?.forkedFrom, source != id,
            source.wholeMatch(of: /[A-Za-z0-9_-]{1,160}/) != nil
        else { return nil }
        return source
    }
    var draft: Draft {
        get { drafts[route.id ?? ""] ?? Draft() }
        set { drafts[route.id ?? ""] = newValue }
    }

    var settingsIssue: String? {
        if let id = route.id, permissionReview.contains(id) {
            return "The session changed permissions. Review Options before sending."
        }
        if draft.options.usesFullAccess && conversation?.live != true {
            if !hasPendingFullAccess || !canAllowFullAccess {
                return "Review permissions in Options before starting this session."
            }
        }
        guard let id = route.id, customized.contains(id) else { return nil }
        return conversation?.settingsConflict(draft)
    }

    var canSend: Bool {
        online && !awaitingSnapshot && can("chat") && !submitting && !acting && !importingImages && trust == nil
            && folder != nil && draft.hasContent && session?.external != true && session?.archived != true
            && conversation?.state != "stopping" && settingsIssue == nil
            && (route == .home
                || (conversation?.loaded == true && (session?.live == nil || conversation?.live == true)))
    }

    func can(_ permission: String) -> Bool { account?.can.contains(permission) == true }

    func start() {
        guard serviceTask == nil, !closing else { return }
        connection = .starting
        lifecycle += 1
        let tag = lifecycle
        serviceTask = Task {
            defer { if lifecycle == tag { serviceTask = nil } }
            do {
                let identity = try await backend.signIn()
                guard !Task.isCancelled else { return }
                account = identity
                var failures = 0
                while !Task.isCancelled {
                    do {
                        try await backend.connect()
                        let greeting = try await backend.receive()
                        guard greeting.type == "hello" else { throw BackendError.invalidResponse }
                        guard !Task.isCancelled else { break }
                        connection = .ready
                        accept(greeting)
                        refreshUsage()
                        keepAlive()
                        while !Task.isCancelled {
                            let event = try await backend.receive()
                            guard !Task.isCancelled else { break }
                            failures = 0
                            accept(event)
                        }
                    } catch {
                        heartbeat?.cancel()
                        await backend.disconnect()
                        guard !Task.isCancelled else { break }
                        draft.resetFullAccess()
                        failures += 1
                        guard failures <= 5 else { throw BackendError.offline }
                        connection = .reconnecting
                        try await Task.sleep(for: .seconds(min(failures * 2, 8)))
                        do { account = try await backend.identity() } catch BackendError.offline { continue }
                    }
                }
            } catch {
                if !Task.isCancelled {
                    listing = false
                    connection = .failed(error.localizedDescription)
                }
            }
        }
    }

    private func keepAlive() {
        heartbeat?.cancel()
        lastReply = .now
        heartbeat = Task {
            var ticks = 0
            do {
                while !Task.isCancelled {
                    try await Task.sleep(for: .seconds(10))
                    let sent = ContinuousClock.now
                    try await backend.ping()
                    try await Task.sleep(for: .seconds(5))
                    if lastReply < sent {
                        await backend.disconnect()
                        return
                    }
                    ticks += 1
                    if ticks.isMultiple(of: 2) { refreshUsage() }
                }
            } catch {
                if !Task.isCancelled { await backend.disconnect() }
            }
        }
    }

    func shutdown() async {
        closing = true
        imageImport = nil
        lifecycle += 1
        for task in [
            serviceTask, heartbeat, indexTask, historyTask, catalogTask, teamTask, usageTask, comparisonTask,
        ] { task?.cancel() }
        await backend.shutdown()
    }

    private func accept(_ frame: Frame) {
        lastReply = .now
        switch frame.type {
        case "hello":
            live = Dictionary((frame.live ?? []).map { ($0.sessionId, $0) }, uniquingKeysWith: { _, new in new })
            subscribe()
            refresh()
            refreshComparisons()
        case "live":
            guard let update = frame.status else { return }
            let active = update.state != "exited" && update.kind == "chat"
            live[update.sessionId] = active ? update : nil
            if let i = sessions.firstIndex(where: { $0.id == update.sessionId }) {
                sessions[i].live = active ? update : nil
            } else if active {
                sessions.insert(.from(update), at: 0)
            }
            if update.sessionId == route.id, active, conversation?.epoch == nil { subscribe() }
        case "sessions_changed":
            refresh(delay: true)
            if let id = route.id, conversation?.busy != true,
                frame.ids?.isEmpty != false || frame.ids?.contains(id) == true
            {
                loadHistory()
            }
        case "usage": if let usage = frame.usage { applyUsage(usage) }
        case "event", "snapshot", "not_live":
            guard frame.sessionId == route.id, let result = conversation?.ingest(frame, generation: generation)
            else { return }
            if result == .refresh && (frame.type == "snapshot" || frame.type == "not_live") {
                awaitingSnapshot = false
            }
            if frame.type == "snapshot" || frame.event?.type == "state"
                || frame.event?.message?["subtype"].text == "init"
            {
                inheritSettings()
            }
            if deliveries[route.id ?? ""]?.isEmpty == false { reconcileDeliveries() }
            switch result {
            case .resync: subscribe()
            case .refresh: loadHistory()
            default: break
            }
        default: break
        }
    }

    func refreshComparisons() {
        guard online else { return }
        comparisonRevision += 1
        comparisonTask?.cancel()
        comparisonTask = Task {
            do {
                repeat {
                    let groups = try await backend.comparisons()
                    try Task.checkCancellation()
                    comparisons = groups.filter(\.unfinished)
                    comparisonsIssue = nil
                    guard route == .home && groups.contains(where: { $0.status == "preparing" }) else { break }
                    try await Task.sleep(for: .milliseconds(2500))
                } while !Task.isCancelled
            } catch {
                if !Task.isCancelled { comparisonsIssue = error.localizedDescription }
            }
        }
    }

    func refresh(delay: Bool = false) {
        guard online else { return }
        revision += 1
        let attempt = revision
        indexTask?.cancel()
        indexTask = Task {
            defer { if attempt == revision { listing = false } }
            do {
                if delay { try await Task.sleep(for: .milliseconds(250)) }
                let rows = try await backend.sessions()
                guard !Task.isCancelled, revision == attempt else { return }
                let ids = Set(rows.map(\.id))
                let additional = live.values.filter { $0.kind == "chat" && !ids.contains($0.sessionId) }
                sessions =
                    additional.map(Session.from)
                    + rows.map { item in
                        var item = item
                        item.live = live[item.id]
                        return item
                    }
                let paths = try await backend.folders()
                guard !Task.isCancelled, revision == attempt else { return }
                folders = paths
                if route == .archive {
                    let values = try await backend.sessions(archived: true)
                    if !Task.isCancelled && revision == attempt { archived = values }
                }
            } catch { report(error) }
        }
    }

    func refreshUsage() {
        guard online else { return }
        usageTask?.cancel()
        usageRevision += 1
        let revision = usageRevision
        usageTask = Task {
            do {
                let result = try await backend.usage()
                if !Task.isCancelled, revision == usageRevision { applyUsage(result) }
            } catch {
                if !Task.isCancelled && revision == usageRevision {
                    usageIssue = "Usage unavailable"
                    usage = nil
                }
            }
        }
    }

    private func applyUsage(_ value: Usage) {
        guard (usage?.observedAt ?? 0) <= (value.observedAt ?? 0) else { return }
        usage = value
        usageIssue = value.refreshFailed == true ? "Usage unavailable" : nil
    }

    func loadModels() {
        catalogTask?.cancel()
        loadingModels = true
        modelIssue = nil
        let path = folders.first { $0.path == folder && $0.trusted && $0.exists }?.path
        catalogTask = Task {
            defer { if !Task.isCancelled { loadingModels = false } }
            do {
                let result = try await backend.models(project: path)
                if !Task.isCancelled { catalog = result }
            } catch {
                if !Task.isCancelled {
                    catalog = nil
                    modelIssue = error.localizedDescription
                }
            }
        }
    }

    func loadTeams() {
        teamTask?.cancel()
        loadingTeams = true
        teamIssue = nil
        teamTask = Task {
            defer { if !Task.isCancelled { loadingTeams = false } }
            do {
                let result = try await backend.teams()
                if !Task.isCancelled { teams = result }
            } catch {
                if !Task.isCancelled {
                    teams = nil
                    teamIssue = error.localizedDescription
                }
            }
        }
    }

    // Match Rust's canonical path. Foundation can shorten /private/tmp back to /tmp.
    private static func canonicalPath(_ path: String) -> String? {
        guard path.hasPrefix("/"), !path.utf8.contains(0), let resolved = realpath(path, nil) else { return nil }
        defer { free(resolved) }
        return String(validatingCString: resolved)
    }

    func chooseFolder(_ selected: String) {
        guard !submitting && trust == nil else { return }
        let path = Self.canonicalPath(selected) ?? selected
        if workingFolder != path {
            imageImport = nil
            if workingFolder == nil {
                drafts[""]?.fullAccessLaunch?.folder = path
            } else {
                drafts[""]?.resetFullAccess()
            }
            drafts[""]?.resetSharing()
        }
        workingFolder = path
        catalog = nil
        catalogTask?.cancel()
        loadingModels = false
        focusRequest += 1
    }

    func navigate(_ destination: Destination) {
        guard trust == nil else { return }
        drafts[route.id ?? ""]?.resetFullAccess()
        imageImport = nil
        searchOpen = false
        historyTask?.cancel()
        historyLoading = false
        refreshAfterPage = false
        catalogTask?.cancel()
        loadingModels = false
        catalog = nil
        route = destination
        conversation = destination.id.map(Conversation.init)
        if destination == .home {
            focusRequest += 1
            refreshComparisons()
        }
        if destination == .archive {
            listing = online
            refresh()
        }
        subscribe()
        if destination.id != nil { loadHistory() }
    }

    func reload() {
        if case .failed = connection {
            start()
            return
        }
        refresh()
        refreshUsage()
        refreshComparisons()
        subscribe()
        if route.id != nil { loadHistory() }
    }

    private func subscribe() {
        generation += 1
        awaitingSnapshot = route.id != nil
        guard online else { return }
        let tag = generation
        let id = route.id
        Task {
            guard tag == generation else { return }
            do { try await backend.subscribe(id, generation: tag) } catch {
                if tag == generation { await backend.disconnect() }
            }
        }
    }

    func loadHistory(older: Bool = false) {
        guard let id = route.id, online else { return }
        if historyLoading {
            if !older { refreshAfterPage = true }
            return
        }
        let cursor = older ? conversation?.cursor : nil
        guard !older || (cursor != nil && !historyLoading) else { return }
        historyTask?.cancel()
        historyLoading = true
        historyTask = Task {
            defer {
                if !Task.isCancelled {
                    historyLoading = false
                    if refreshAfterPage {
                        refreshAfterPage = false
                        loadHistory()
                    }
                }
            }
            do {
                var page = try await backend.history(id, before: cursor)
                // A busy turn can overrun the newest page while this window has older
                // pages open. Bridge only the gap already observed over the socket.
                var distance = older ? 0 : conversation?.tailDistance(to: page.cursor) ?? 0
                while distance > 0, page.hasMore, page.cursorReset != true, let before = page.cursor {
                    try Task.checkCancellation()
                    let earlier = try await backend.history(id, before: before, limit: max(150, distance))
                    if earlier.cursorReset == true {
                        page = earlier
                        break
                    }
                    guard !earlier.records.isEmpty, earlier.cursor != before else { break }
                    page = page.prepending(earlier)
                    distance -= earlier.records.count
                }
                guard !Task.isCancelled, route.id == id else { return }
                conversation?.merge(page, older: older)
                inheritSettings()
                reconcileDeliveries()
            } catch { report(error) }
        }
    }

    private func inheritSettings() {
        guard let id = route.id, let conversation else { return }
        if conversation.live { drafts[id]?.fullAccessLaunch = nil }
        if customized.contains(id) {
            if conversation.live, let mode = conversation.mode {
                if mode == draft.options.permissionMode {
                    permissionReview.remove(id)
                } else {
                    permissionReview.insert(id)
                }
            }
            return
        }
        var value = draft
        value.options.model = conversation.model
        value.options.effort = conversation.effort
        // History has no permission field. Never infer workspace write access
        // from the absence of a running process.
        value.options.permissionMode = conversation.mode ?? "dontAsk"
        draft = value
    }

    struct Recovery: Identifiable {
        let id, text, preview: String
    }

    var recoverable: [Recovery] {
        guard let conversation, let pending = deliveries[conversation.id] else { return [] }
        return pending.keys.sorted().compactMap { id in
            guard let item = pending[id] else { return nil }
            let run = conversation.team
            let current = run?["clientUuid"].text == id
            let cancelled =
                conversation.refused.contains(id)
                || (current && ["failed", "stopped"].contains(run?["phase"].text))
            let text: String
            if cancelled {
                text = "Message cancelled"
            } else if !item.waitingForEcho && conversation.loaded && !conversation.busy
                && !conversation.queue.contains(where: { $0.uuid == id })
                && conversation.team?["clientUuid"].text != id
            {
                text = "Delivery unknown. Check the chat before retrying."
            } else {
                return nil
            }
            let count = item.draft.images.count
            let parts = [
                String(item.draft.text.prefix(140)),
                count > 0 ? "\(count) \(count == 1 ? "image" : "images")" : "",
            ]
            return Recovery(id: id, text: text, preview: parts.filter { !$0.isEmpty }.joined(separator: " · "))
        }
    }

    private func reconcileDeliveries() {
        guard let conversation, var pending = deliveries[conversation.id], !pending.isEmpty else { return }
        for (id, delivery) in pending where conversation.accepted(id, draft: delivery.draft) {
            pending[id] = nil
        }
        deliveries[conversation.id] = pending
    }

    func restore(_ id: String) {
        guard let session = route.id, !draft.hasContent, !importingImages,
            recoverable.contains(where: { $0.id == id }),
            let saved = deliveries[session]?[id]?.draft
        else { return }
        draft.text = saved.text
        draft.images = saved.images
        deliveries[session]?[id] = nil
        focusRequest += 1
    }

    func discardRecovery(_ id: String) {
        guard let session = route.id, recoverable.contains(where: { $0.id == id }) else { return }
        deliveries[session]?[id] = nil
    }

    func beginImport(count: Int) -> UUID? {
        guard !submitting, !importingImages, !closing, trust == nil, count > 0, route == .home || route.id != nil
        else { return nil }
        guard draft.ways == 1 else {
            error = "Choose one way before attaching an image."
            return nil
        }
        guard count <= Picture.maximumCount - draft.images.count else {
            error = "Attach up to 10 images per message."
            return nil
        }
        let token = UUID()
        imageImport = token
        return token
    }

    func completeImport(_ token: UUID, result: Result<[Picture], Error>) {
        guard token == imageImport else { return }
        imageImport = nil
        do {
            let pictures = try result.get()
            guard !submitting, draft.ways == 1, pictures.count <= Picture.maximumCount - draft.images.count else {
                throw BackendError.invalid("Your draft changed. Review its attachments before adding images.")
            }
            draft.images += pictures
            focusRequest += 1
        } catch { report(error) }
    }

    func reviewSettings() -> SettingsReview {
        let current = conversation
        var initial = draft
        if current?.live == true {
            // A new branch can be live before the provider reports its initial permission mode.
            if let mode = current?.mode { initial.options.permissionMode = mode }
        } else if (initial.options.usesFullAccess && !hasPendingFullAccess)
            || route.id.map(permissionReview.contains) == true
        {
            initial.options.permissionMode = "dontAsk"
            initial.fullAccessLaunch = nil
        }
        return SettingsReview(
            generation: generation, destination: route, folder: folder, epoch: current?.epoch,
            model: current?.model,
            mode: current?.mode, effort: current?.effort, draft: initial)
    }

    func configure(
        options: Launch, team: Team?, reviewing review: SettingsReview, confirmedFullAccess: Bool = false
    ) async throws {
        guard online, !awaitingSnapshot, can("session_mode"), !submitting && !acting, trust == nil else {
            throw BackendError.invalid("Wait for an active connection and try again.")
        }
        let changed = BackendError.invalid(
            "The session settings changed. Close this sheet and review the current options.")
        func stillCurrent() -> Bool {
            online && !awaitingSnapshot && !closing && can("session_mode") && generation == review.generation
                && route == review.destination && folder == review.folder && draft.ways == review.draft.ways
                && conversation?.epoch == review.epoch && (!options.usesFullAccess || canAllowFullAccess)
        }
        guard stillCurrent(), review.mode == conversation?.mode, review.model == conversation?.model,
            review.effort == conversation?.effort
        else { throw changed }
        let keepingFullAccess =
            review.draft.options.usesFullAccess
            && (conversation?.live == true
                ? (review.mode ?? draft.options.permissionMode) == Launch.fullAccess
                : hasPendingFullAccess && review.draft.fullAccessLaunch == draft.fullAccessLaunch)
        if options.usesFullAccess && !keepingFullAccess && !confirmedFullAccess {
            throw BackendError.invalid("Confirm Full access in Options before applying it.")
        }
        if options.usesFullAccess && !keepingFullAccess && review.draft.options.usesFullAccess {
            throw changed
        }
        let changingMode = options.permissionMode != review.draft.options.permissionMode
        if changingMode, conversation?.busy == true {
            throw BackendError.invalid("Wait for the current turn to finish before changing permissions.")
        }
        guard draft.ways == 1 || team == nil else {
            throw BackendError.invalid(
                "Choose one way before selecting a team or a direct Antigravity or Astra model.")
        }
        let destination = route
        if let id = destination.id, let current = conversation {
            acting = true
            defer { acting = false }
            do {
                let live = try await backend.liveSettings(id)
                guard stillCurrent(), review.matches(live), conversation?.mode == review.mode else {
                    throw changed
                }
                let permissionsOnly =
                    changingMode && options.model == review.draft.options.model
                    && options.effort == review.draft.options.effort && team == review.draft.team
                if current.live && team == nil && !permissionsOnly {
                    if options.model != current.model {
                        try await backend.control(
                            id, "set_model", body: ["model": .string(options.model ?? "default")])
                    }
                    if options.effort != current.effort
                        || (current.model != options.model && options.effort != nil)
                    {
                        guard stillCurrent(), conversation?.mode == review.mode else { throw changed }
                        try await backend.control(
                            id, "set_effort", body: ["effort": options.effort.map(JSON.string) ?? .null])
                    }
                }
                if current.live && changingMode {
                    // A different client can replace the process during a model or effort update.
                    if options.usesFullAccess {
                        guard let latest = try await backend.liveSettings(id),
                            latest.startedAt == review.epoch, latest.permissionMode == review.mode,
                            latest.cwd == review.folder,
                            latest.state == "idle", latest.pending.isEmpty
                        else { throw changed }
                    }
                    guard stillCurrent(), conversation?.mode == review.mode else { throw changed }
                    try await backend.control(
                        id, "set_permission_mode", body: ["mode": .string(options.permissionMode)])
                }
            } catch {
                if route == destination { subscribe() }
                throw error
            }
        }
        guard stillCurrent() else { throw changed }
        if let id = route.id {
            customized.insert(id)
            permissionReview.remove(id)
        }
        if options.usesFullAccess && review.epoch == nil {
            if !keepingFullAccess {
                draft.fullAccessLaunch = Draft.FullAccessLaunch(
                    session: route.id, folder: folder, ways: draft.ways,
                    previousMode: review.draft.options.permissionMode)
            }
        } else {
            draft.fullAccessLaunch = nil
        }
        draft.options = options
        draft.select(team)
    }

    func submit(priority: String = "next") {
        guard canSend, let folder else { return }
        let item = Submission(
            session: route.id, cwd: folder, draft: draft, priority: priority,
            wasLive: conversation?.live == true)
        guard item.draft.text.utf8.count <= 400_000 else {
            error = "The message is too long."
            return
        }
        if item.draft.ways != 1 {
            do { _ = try ComparisonRequest(item) } catch {
                report(error)
                return
            }
        }
        submitting = true
        Task {
            defer { submitting = false }
            do {
                if item.session == nil {
                    let result = try await backend.check(folder)
                    if item.draft.options.usesFullAccess && result.path != item.cwd {
                        drafts[""]?.resetFullAccess()
                        throw BackendError.invalid(
                            "The folder changed. Select it again before allowing Full access.")
                    }
                    let verified = Submission(
                        session: nil, cwd: result.path, draft: item.draft, priority: priority)
                    if !result.trusted {
                        try askTrust(verified)
                        return
                    }
                    try await deliver(verified, trustFolder: false)
                } else {
                    try await deliver(item, trustFolder: false)
                }
            } catch { report(error) }
        }
    }

    private func askTrust(_ item: Submission) throws {
        guard can("trust_folder"), route.id == item.session, item.session != nil || route == .home else {
            throw BackendError.invalid("Return to this project to review folder trust before sending.")
        }
        trust = item
    }

    private func validateLaunch(_ item: Submission) async throws {
        guard !item.wasLive && item.draft.options.usesFullAccess else { return }
        if let id = item.session, try await backend.liveSettings(id, savedIn: item.cwd) != nil {
            throw BackendError.invalid("This session is already running. Review its current permissions.")
        }
        guard online, !awaitingSnapshot, !closing, canAllowFullAccess,
            route == (item.session.map(Destination.session) ?? .home),
            folder == item.cwd, Self.canonicalPath(item.cwd) == item.cwd, hasPendingFullAccess,
            item.draft.fullAccessLaunch == draft.fullAccessLaunch
        else { throw BackendError.invalid("Review Full access again in Options before sending.") }
    }

    private func consumeLaunch(_ item: Submission, accepted: Bool) {
        let key = item.session ?? ""
        guard let grant = item.draft.fullAccessLaunch, drafts[key]?.fullAccessLaunch == grant else { return }
        if accepted && item.session != nil {
            // Retain the requested mode for snapshot reconciliation, but never authorize another resume.
            drafts[key]?.fullAccessLaunch = nil
        } else {
            drafts[key]?.resetFullAccess()
        }
    }

    func resolveTrust(allow: Bool) {
        guard let item = trust else { return }
        trust = nil
        guard allow && online && !submitting else {
            consumeLaunch(item, accepted: false)
            return
        }
        submitting = true
        Task {
            defer { submitting = false }
            do {
                try await validateLaunch(item)
                try await backend.trustFolder(item.cwd)
                try await deliver(item, trustFolder: true)
            } catch {
                consumeLaunch(item, accepted: false)
                report(error)
            }
        }
    }

    private func deliver(_ item: Submission, trustFolder: Bool) async throws {
        let response: Started
        do {
            try await validateLaunch(item)
            if item.draft.ways > 1 {
                let group = try await backend.compare(item)
                consumeLaunch(item, accepted: true)
                drafts[""]?.clearSubmittedContent(matching: item.draft)
                drafts[""]?.ways = 1
                workingFolder = item.cwd
                comparisons.removeAll { $0.id == group.id }
                comparisons.insert(group, at: 0)
                if route == .home { navigate(.comparison(group.id)) }
                refreshComparisons()
                refresh()
                return
            }
            response = try await backend.send(item)
            consumeLaunch(item, accepted: true)
        } catch BackendError.rejected(_, "untrusted_folder", _) where !trustFolder {
            try askTrust(item)
            return
        } catch {
            consumeLaunch(item, accepted: false)
            refresh()
            if item.draft.ways > 1 { refreshComparisons() }
            throw error
        }
        var cleared = item.draft
        cleared.fullAccessLaunch = nil
        if let uuid = response.messageUuid {
            let id = response.sessionId
            deliveries[id, default: [:]][uuid] = Delivery(draft: item.draft)
            reconcileDeliveries()
            // HTTP acceptance often beats the first live echo by a few seconds.
            if deliveries[id]?[uuid] != nil {
                Task { [weak self] in
                    do { try await Task.sleep(for: .seconds(5)) } catch { return }
                    self?.deliveries[id]?[uuid]?.waitingForEcho = false
                }
            }
        }
        cleared.text = ""
        cleared.images = []
        let key = item.session ?? ""
        drafts[key]?.clearSubmittedContent(matching: item.draft)
        if item.session == nil {
            drafts[response.sessionId] = cleared
            drafts[""]?.resetSharing()
            if cleared.team != nil || cleared.options != Launch() { customized.insert(response.sessionId) }
            workingFolder = item.cwd
            if route == .home { navigate(.session(response.sessionId)) }
        } else if route.id == response.sessionId && conversation?.live != true {
            subscribe()
        }
        refresh()
    }

    func finishComparison(_ reviewed: AttemptGroup, action: ComparisonAction) {
        guard !acting, online, can("discard"), route == .comparison(reviewed.id) else { return }
        error = nil
        acting = true
        Task {
            defer {
                acting = false
                refreshComparisons()
                refresh()
            }
            do { try await backend.finishComparison(reviewed, action: action) } catch {
                if !closing { self.error = "Comparison in \(reviewed.name) — \(error.localizedDescription)" }
            }
        }
    }

    func fork(
        _ id: String, folder path: String, trustReviewed: Bool, options: Launch, confirmedFullAccess: Bool = false
    ) async throws {
        guard online, !awaitingSnapshot, !acting, !submitting, !importingImages, can("chat"), route.id == id,
            folder == path
        else {
            throw BackendError.invalid("Return to this session to create its branch.")
        }
        guard !options.usesFullAccess || (canAllowFullAccess && confirmedFullAccess) else {
            throw BackendError.invalid("Confirm Full access for this branch before continuing.")
        }
        let reviewedGeneration = generation
        acting = true
        defer {
            acting = false
            refresh()
        }
        let current = try await backend.check(path)
        guard current.path == path else { throw BackendError.invalid("The session’s folder changed.") }
        if !current.trusted {
            guard trustReviewed, can("trust_folder") else {
                throw BackendError.invalid("Review folder trust before branching.")
            }
            try await backend.trustFolder(path)
        }
        if options.usesFullAccess {
            _ = try await backend.liveSettings(id, savedIn: path)
            guard Self.canonicalPath(path) == path else {
                throw BackendError.invalid("The original project folder changed. Review it again.")
            }
        }
        guard route.id == id, folder == path, online, generation == reviewedGeneration,
            !options.usesFullAccess || canAllowFullAccess
        else { throw BackendError.invalid("The selected session changed.") }
        let next = try await backend.fork(id, options: options, confirmedFullAccess: confirmedFullAccess)
        parents[next] = id
        var nextDraft = Draft(options: options, team: drafts[id]?.team, previousDirect: drafts[id]?.previousDirect)
        nextDraft.resetSharing()
        drafts[next] = nextDraft
        customized.insert(next)
        if route.id == id { navigate(.session(next)) }
    }

    func canPreviewRewind(_ target: RewindTarget) -> Bool {
        guard online, !awaitingSnapshot, !submitting, !acting, can("read"),
            route.id == target.session, let chat = conversation, chat.id == target.session, chat.loaded,
            chat.epoch == target.epoch, chat.state == "idle", chat.queue.isEmpty, chat.pending.isEmpty,
            session?.archived != true, session?.external != true
        else { return false }
        return chat.rows.contains {
            $0.id == target.turn.id && SessionChanges.Turn.anchor($0, number: target.turn.number) == target.turn
        }
    }

    func rewind(_ reviewed: RewindPlan) async throws {
        guard can("discard"), canPreviewRewind(reviewed.target) else {
            throw BackendError.invalid("This session changed. Review the files again before rewinding.")
        }
        acting = true
        defer { acting = false }
        try await backend.rewind(reviewed)
        refresh()
    }

    func rate(_ session: String, report: TeamReview, agent: JSON, helpful: Bool?) async throws {
        guard online, !acting, can("chat"), can("session_mode"), route.id == session else {
            throw BackendError.invalid("Return to the active conversation to rate this report.")
        }
        let latest = conversation?.latest(report) ?? report
        guard latest == report else {
            throw BackendError.invalid("The report changed. Review the latest results.")
        }
        acting = true
        defer { acting = false }
        let updated = try await backend.rate(session, report: report, agent: agent, helpful: helpful)
        if route.id == session { conversation?.applyReview(updated) }
    }

    func perform(_ operation: @escaping @Sendable (Backend) async throws -> Void) {
        guard !acting else { return }
        acting = true
        Task {
            defer { acting = false }
            do {
                try await operation(backend)
                refresh()
            } catch { report(error) }
        }
    }

    func respond(to input: Pending, allow: Bool, answers: [String: JSON]? = nil) {
        guard online, !awaitingSnapshot, can(allow ? "approve" : "stop"), let id = route.id,
            conversation?.pending.contains(where: { $0.id == input.id }) == true
        else { return }
        error = nil
        perform { backend in try await backend.answer(id, pending: input, allow: allow, answers: answers) }
    }

    func interrupt() {
        guard let id = route.id, can("stop"), online, !awaitingSnapshot else { return }
        perform { backend in try await backend.control(id, "interrupt") }
    }

    func report(_ issue: Error) {
        guard !Task.isCancelled, !closing else { return }
        error = issue.localizedDescription
    }
}
