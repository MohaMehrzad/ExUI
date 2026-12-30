import Foundation

enum BackendError: LocalizedError, Sendable, Equatable {
    case launcher, invalidLogin, offline, revoked, invalidResponse, uncertain, uncertainRewind
    case rejected(Int, String, String)
    case invalid(String)

    var errorDescription: String? {
        switch self {
        case .launcher: "ExUI could not start the Rust service. Check the ExUI logs or run exui doctor."
        case .invalidLogin: "ExUI could not verify the local service’s sign-in link."
        case .offline: "The local ExUI service is unavailable."
        case .revoked: "This device’s session ended. Reconnect to sign in again."
        case .invalidResponse: "This response is incompatible with ExUI for Mac. Check the server version."
        case .uncertain:
            "ExUI couldn’t confirm that action. Check the session before trying again. It may have succeeded."
        case .uncertainRewind:
            "ExUI couldn’t confirm the rewind. Files may already have changed. Inspect the working folder before trying again."
        case .rejected(_, _, let reason), .invalid(let reason): reason
        }
    }
}

struct Login: Sendable {
    let base: URL
    let token: String

    init(_ output: String) throws {
        let line = output.trimmingCharacters(in: .newlines)
        guard let match = line.wholeMatch(of: /http:\/\/localhost:([0-9]{1,5})\/login#t=([A-Za-z0-9_-]{1,256})/),
            let port = UInt16(match.1), port > 0,
            let url = URL(string: "http://127.0.0.1:\(port)")
        else { throw BackendError.invalidLogin }
        base = url
        token = String(match.2)
    }
}

struct Launcher: Sendable {
    let executable: URL
    var environment: [String: String]?

    func run(browser: Bool = false) async throws -> String {
        let process = Process()
        process.executableURL = executable
        process.arguments = browser ? ["open"] : ["open", "--print"]
        if let environment { process.environment = environment }
        process.currentDirectoryURL = executable.deletingLastPathComponent()
        process.standardInput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        let pipe = Pipe()
        process.standardOutput = pipe
        // The trusted helper returns a single short line. Its detached server owns its own log.
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            do { try process.run() } catch { throw BackendError.launcher }
            let deadline = ContinuousClock.now + .seconds(85)
            while process.isRunning {
                if ContinuousClock.now >= deadline {
                    process.terminate()
                    throw BackendError.launcher
                }
                try await Task.sleep(for: .milliseconds(60))
            }
            try Task.checkCancellation()
            guard process.terminationStatus == 0 else { throw BackendError.launcher }
            let output = try pipe.fileHandleForReading.read(upToCount: 1024) ?? Data()
            return String(decoding: output, as: UTF8.self)
        } onCancel: {
            if process.isRunning { process.terminate() }
        }
    }
}

private final class LocalOnly: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
        completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}

struct CheckedFolder: Decodable, Sendable {
    let path: String
    let trusted: Bool
}

actor Backend {
    private let launcher: Launcher
    private let transport: URLSession
    private let cookies: HTTPCookieStorage?
    private var base: URL?
    private var socket: URLSessionWebSocketTask?
    private var subscribed: String?
    private var lastSubscription: Int64 = -1

    init(launcher: Launcher) {
        self.launcher = launcher
        let config = URLSessionConfiguration.ephemeral
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.timeoutIntervalForRequest = 45
        config.urlCache = nil
        config.urlCredentialStorage = nil
        config.connectionProxyDictionary = [:]
        config.httpCookieAcceptPolicy = .always
        cookies = config.httpCookieStorage
        transport = URLSession(configuration: config, delegate: LocalOnly(), delegateQueue: nil)
    }

    func signIn() async throws -> Identity {
        let link = try Login(await launcher.run())
        try Task.checkCancellation()
        if link.base != base {
            for cookie in cookies?.cookies ?? [] { cookies?.deleteCookie(cookie) }
        }
        base = link.base
        let credentials = ["token": link.token, "deviceName": "ExUI for Mac"]
        _ = try await request("auth/exchange", method: "POST", body: JSONEncoder().encode(credentials))
        return try await identity()
    }

    func identity() async throws -> Identity {
        let account: Identity = try await read("auth/me")
        guard !account.remote, account.can.contains("read") else { throw BackendError.invalidResponse }
        guard account.supportsSubscriptions else {
            throw BackendError.invalid(
                "The active server is ExUI \(account.version). This build needs ExUI 0.5.6 or a later 0.5 release. Finish any active work before switching servers."
            )
        }
        return account
    }

    func shutdown() async {
        disconnect()
        if base != nil {
            do {
                _ = try await request("auth/logout", method: "POST", body: Data("{}".utf8))
            } catch {
                // The server may already be gone. Never retry or prevent the user quitting.
            }
        }
        base = nil
        transport.invalidateAndCancel()
    }

    func openWeb() async throws { _ = try await launcher.run(browser: true) }

    private func request(
        _ path: String, query: [URLQueryItem] = [], method: String = "GET",
        body: Data? = nil, previewOnly: Bool = false
    ) async throws -> Data {
        guard let base else { throw BackendError.offline }
        var url = base.appending(path: "api/" + path)
        if !query.isEmpty {
            var components = URLComponents(url: url, resolvingAgainstBaseURL: false)
            components?.queryItems = query
            // Axum interprets a literal plus as a space in form-encoded queries.
            let encoded = components?.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B")
            components?.percentEncodedQuery = encoded
            guard let target = components?.url else { throw BackendError.invalidResponse }
            url = target
        }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue(base.absoluteString, forHTTPHeaderField: "Origin")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        let needsCSRF = method != "GET" && path != "auth/exchange"
        let mutation = needsCSRF && !previewOnly
        if needsCSRF {
            guard let csrf = cookies?.cookies(for: url)?.first(where: { $0.name == "exui_csrf" })
            else { throw BackendError.revoked }
            request.setValue(csrf.value, forHTTPHeaderField: "x-exui-csrf")
        }
        if let body {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = body
        }
        if path == "auth/logout" { request.timeoutInterval = 2 }
        let data: Data
        let response: URLResponse
        do { (data, response) = try await transport.data(for: request) } catch {
            if Task.isCancelled { throw CancellationError() }
            throw mutation ? BackendError.uncertain : BackendError.offline
        }
        guard let http = response as? HTTPURLResponse, response.url == url else {
            throw mutation ? BackendError.uncertain : BackendError.invalidResponse
        }
        if http.statusCode == 401 { throw BackendError.revoked }
        guard (200..<300).contains(http.statusCode) else {
            if mutation && http.statusCode >= 500 { throw BackendError.uncertain }
            struct Failure: Decodable {
                struct Detail: Decodable { let code, message: String }
                let error: Detail
            }
            let error = try? JSONDecoder().decode(Failure.self, from: data).error
            throw BackendError.rejected(
                http.statusCode, error?.code ?? "http_error",
                error?.message ?? "The server returned HTTP \(http.statusCode).")
        }
        return data
    }

    func read<T: Decodable & Sendable>(_ path: String, query: [URLQueryItem] = []) async throws -> T {
        let data = try await request(path, query: query)
        do { return try JSONDecoder().decode(T.self, from: data) } catch { throw BackendError.invalidResponse }
    }

    private func sessionPath(_ id: String) throws -> String {
        guard id.wholeMatch(of: /[A-Za-z0-9_-]{1,160}/) != nil else {
            throw BackendError.invalid("Invalid session identifier.")
        }
        return "sessions/\(id)"
    }

    func sessions(search: String = "", archived: Bool = false) async throws -> [Session] {
        var query = [URLQueryItem(name: "limit", value: "400")]
        if !search.isEmpty { query.append(.init(name: "q", value: search)) }
        if archived { query.append(.init(name: "archived", value: "true")) }
        return try await read("sessions", query: query)
    }

    func folders() async throws -> [Workspace] { try await read("workspaces") }
    func usage() async throws -> Usage { try await read("control/usage") }
    func models(project: String?) async throws -> ModelCatalog {
        try await read("control/models", query: project.map { [.init(name: "project", value: $0)] } ?? [])
    }
    func teams() async throws -> TeamCatalog { try await read("control/agent-team") }

    func projectMemory(in project: String) async throws -> ProjectMemory {
        let book: ProjectMemory = try await read(
            "control/team-memory", query: [.init(name: "project", value: project)])
        guard !book.scope.isEmpty, book.revision >= 0, book.validEntries
        else {
            throw BackendError.invalidResponse
        }
        return book
    }

    private func postMemory(_ context: ProjectMemory.Context, _ body: [String: JSON]) async throws -> Data {
        guard !context.scope.isEmpty, context.revision >= 0, context.revision < Int64.max else {
            throw BackendError.invalidResponse
        }
        return try await request(
            "control/team-memory",
            query: [.init(name: "project", value: context.project), .init(name: "scope", value: context.scope)],
            method: "POST", body: JSONEncoder().encode(body), previewOnly: body["action"] == .string("preview"))
    }

    func previewSource(_ path: String, in context: ProjectMemory.Context) async throws -> ProjectMemory.Preview {
        guard MemoryDraft.validPath(path) else {
            throw BackendError.invalid("Choose a project-relative text file.")
        }
        let data = try await postMemory(
            context,
            [
                "action": .string("preview"), "expectedRevision": .integer(context.revision),
                "anchor": .string(path),
            ])
        guard let contents = try? JSONDecoder().decode(ProjectMemory.Preview.Contents.self, from: data),
            !contents.digest.isEmpty, contents.text.utf8.count <= 16 * 1024
        else { throw BackendError.invalidResponse }
        return ProjectMemory.Preview(context: context, path: path, contents: contents)
    }

    func changeMemory(_ change: ProjectMemory.Change, in context: ProjectMemory.Context) async throws
        -> ProjectMemory
    {
        let data = try await postMemory(context, change.body(for: context))
        guard let book = try? JSONDecoder().decode(ProjectMemory.self, from: data),
            change.matches(book, in: context)
        else { throw BackendError.uncertain }
        return book
    }
    func check(_ folder: String) async throws -> CheckedFolder {
        let data = try await request("workspaces", method: "POST", body: JSONEncoder().encode(["path": folder]))
        guard let result = try? JSONDecoder().decode(CheckedFolder.self, from: data), result.path.hasPrefix("/")
        else {
            throw BackendError.invalidResponse
        }
        return result
    }

    func history(_ id: String, before: String? = nil, limit: Int = 150) async throws -> TranscriptPage {
        var query = before.map { [URLQueryItem(name: "before", value: $0)] } ?? []
        query.append(.init(name: "limit", value: String(min(max(1, limit), 1000))))
        return try await read(sessionPath(id) + "/messages", query: query)
    }

    func export(_ id: String) async throws -> SessionExport {
        try await read(sessionPath(id) + "/export")
    }

    func fullOutput(_ id: String, reference: ToolOutput.Reference) async throws -> ToolOutput {
        let uuid = try reference.recordComponent()
        let record: JSON = try await read(sessionPath(id) + "/records/" + uuid)
        return try reference.resolve(record, session: id)
    }

    func rate(_ id: String, report: TeamReview, agent: JSON, helpful: Bool?) async throws -> TeamReview {
        let body = try report.rating(agent, helpful: helpful)
        let response = try await request(
            sessionPath(id) + "/team-rating", method: "POST",
            body: JSONEncoder().encode(body))
        guard let run = try? JSONDecoder().decode(JSON.self, from: response),
            run["turnId"] == body["turnId"], run["messageId"] == body["messageId"],
            TeamReview(run).sameRun(as: report),
            run["agents"].items.contains(where: {
                $0["id"] == agent["id"] && $0["model"] == agent["model"] && $0["helpful"] == body["helpful"]
            })
        else { throw BackendError.uncertain }
        return TeamReview(run)
    }

    struct LiveSettings: Decodable, Sendable {
        let sessionId: String
        let cwd: String?
        let state: String
        let pending: [Pending]
        let queue: [QueueItem]
        let startedAt: Int64
        let model, permissionMode: String?
        let `init`: JSON?
        var effort: String? { `init`?["effort"].text }
    }

    func liveSettings(_ id: String, savedIn folder: String? = nil) async throws -> LiveSettings? {
        struct Detail: Decodable {
            struct Summary: Decodable {
                let sessionId: String
                let cwd: String?
            }
            let sessionId: String
            let summary: Summary?
            let snapshot: LiveSettings?
        }
        let path = try sessionPath(id)
        // A new transcript can be indexed before its first complete row gives Rust the folder.
        // Recheck only a missing folder on a stopped session. Never replay the send or fork.
        var delays = [100, 200, 400, 800, 1000].makeIterator()
        while true {
            let detail: Detail = try await read(path)
            guard detail.sessionId == id, detail.snapshot == nil || detail.snapshot?.sessionId == id else {
                throw BackendError.invalidResponse
            }
            guard let folder else { return detail.snapshot }
            guard let summary = detail.summary, summary.sessionId == id else { throw BackendError.invalidResponse }
            if let saved = summary.cwd {
                guard saved == folder, detail.snapshot == nil || detail.snapshot?.cwd == folder else {
                    throw BackendError.invalid("The saved session’s project changed. Review its folder again.")
                }
                return detail.snapshot
            }
            guard detail.snapshot == nil, let delay = delays.next() else {
                throw BackendError.invalid("ExUI couldn’t verify the saved folder. Review it before trying again.")
            }
            try await Task.sleep(for: .milliseconds(delay))
        }
    }

    func fork(_ id: String, options: Launch, confirmedFullAccess: Bool = false) async throws -> String {
        guard !options.usesFullAccess || confirmedFullAccess else {
            throw BackendError.invalid("Review branch permissions.")
        }
        struct Fork: Encodable {
            let options: Launch
            let trustFolder = false
        }
        let body = try JSONEncoder().encode(Fork(options: options))
        let data = try await request(sessionPath(id) + "/fork", method: "POST", body: body)
        guard let result = try? JSONDecoder().decode(Started.self, from: data),
            (try? sessionPath(result.sessionId)) != nil, result.sessionId != id
        else { throw BackendError.uncertain }
        return result.sessionId
    }

    func stopSession(_ id: String, epoch: Int64) async throws {
        guard let live = try await liveSettings(id), live.startedAt == epoch, live.state == "idle",
            live.pending.isEmpty, live.queue.isEmpty
        else {
            throw BackendError.invalid(
                "This process changed or has work in progress. Review the session before stopping it.")
        }
        _ = try await request(sessionPath(id) + "/stop", method: "POST", body: Data("{}".utf8))
    }

    func trustFolder(_ path: String) async throws {
        let approved = try await check(path)
        guard approved.path == path else {
            throw BackendError.invalid("The folder changed. Choose it again before sending.")
        }
        let payload: [String: JSON] = ["path": .string(path), "trusted": .bool(true)]
        _ = try await request("workspaces", method: "PATCH", body: JSONEncoder().encode(payload))
    }

    func comparisons() async throws -> [AttemptGroup] {
        try await read("attempts", query: [.init(name: "limit", value: "100")])
    }

    private func comparisonPath(_ id: String, number: Int? = nil) throws -> String {
        guard UUID(uuidString: id) != nil else { throw BackendError.invalid("Invalid comparison identifier.") }
        guard let number else { return "attempts/\(id)" }
        guard (1...4).contains(number) else { throw BackendError.invalid("Invalid attempt number.") }
        return "attempts/\(id)/\(number)"
    }

    func compare(_ item: Submission) async throws -> AttemptGroup {
        let body = try JSONEncoder().encode(ComparisonRequest(item))
        let bytes = try await request("attempts", method: "POST", body: body)
        guard let group = try? JSONDecoder().decode(AttemptGroup.self, from: bytes),
            UUID(uuidString: group.id) != nil
        else { throw BackendError.uncertain }
        return group
    }

    func comparison(_ id: String) async throws -> AttemptGroup {
        let result: AttemptGroup = try await read(comparisonPath(id))
        guard result.id == id else { throw BackendError.invalidResponse }
        return result
    }

    func diff(_ id: String, number: Int) async throws -> AttemptDiff {
        try await read(comparisonPath(id, number: number) + "/diff")
    }

    func finishComparison(_ reviewed: AttemptGroup, action: ComparisonAction) async throws {
        let id = reviewed.id
        let latest = try await comparison(id)
        guard latest.stillMatches(reviewed, for: action) else {
            throw BackendError.invalid("The comparison changed. Review its current state before continuing.")
        }
        switch action {
        case .discard:
            _ = try await request(comparisonPath(id), method: "DELETE")
        case .keep(let n, let revision):
            guard !revision.isEmpty else { throw BackendError.invalid("Refresh the patch before applying it.") }
            _ = try await request(
                comparisonPath(id, number: n) + "/keep", method: "POST",
                body: JSONEncoder().encode(["revision": revision]))
        case .cleanup(let n):
            _ = try await request(comparisonPath(id, number: n) + "/keep", method: "POST", body: Data("{}".utf8))
        }
    }

    func send(_ item: Submission) async throws -> Started {
        struct Message: Encodable {
            let cwd, uuid, priority: String?
            let text: String
            let images: [Picture]
            let options: Launch
            let team: Team?
            let trustFolder: Bool
        }
        let path = try item.session.map { try sessionPath($0) + "/messages" } ?? "sessions"
        let isNew = item.session == nil
        let native = item.draft.nativeCommand
        if native && item.draft.team?.directChat == true {
            throw BackendError.invalid("Choose a regular GPT model for native Codex commands.")
        }
        let launch = try item.launchOptions()
        let body = Message(
            cwd: isNew ? item.cwd : nil, uuid: isNew ? nil : item.id.uuidString,
            priority: isNew ? nil : item.priority, text: item.draft.text,
            images: item.draft.images, options: launch,
            team: native ? nil : item.draft.team, trustFolder: false)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        let data = try await request(path, method: "POST", body: encoder.encode(body))
        guard let started = try? JSONDecoder().decode(Started.self, from: data),
            (try? sessionPath(started.sessionId)) != nil,
            item.session == nil || started.sessionId == item.session
        else { throw BackendError.uncertain }
        return started
    }

    func answer(_ id: String, pending: Pending, allow: Bool, answers: [String: JSON]? = nil) async throws {
        var response: [String: JSON] = ["behavior": .string(allow ? "allow" : "deny")]
        if allow {
            guard pending.allowOnce != false, pending.kind != "question" || answers != nil else {
                throw BackendError.invalid("This request needs a different response.")
            }
            if let answers {
                var input = pending.input.fields
                input["answers"] = .object(answers)
                response["updatedInput"] = .object(input)
            }
        } else {
            response["message"] = .string(
                pending.kind == "question" ? "The user chose not to answer." : "The user declined this action.")
        }
        var payload: [String: JSON] = ["inputId": .string(pending.id), "response": .object(response)]
        if pending.kind == "plan" && allow { payload["thenMode"] = .string("default") }
        _ = try await request(sessionPath(id) + "/answer", method: "POST", body: JSONEncoder().encode(payload))
    }

    private func controlReply(_ id: String, _ subtype: String, body: [String: JSON]) async throws -> Data {
        let payload: [String: JSON] = ["subtype": .string(subtype), "body": .object(body)]
        return try await request(
            sessionPath(id) + "/control", method: "POST", body: JSONEncoder().encode(payload),
            previewOnly: subtype == "rewind_files" && body["dry_run"] == .bool(true))
    }

    func control(_ id: String, _ subtype: String, body: [String: JSON] = [:]) async throws {
        _ = try await controlReply(id, subtype, body: body)
    }

    private func requireIdle(_ target: RewindTarget) async throws {
        guard !target.turn.id.isEmpty, let live = try await liveSettings(target.session),
            live.startedAt == target.epoch, live.state == "idle", live.pending.isEmpty, live.queue.isEmpty
        else {
            throw BackendError.invalid("Wait for this session to be idle, then select the prompt again.")
        }
    }

    func previewRewind(_ target: RewindTarget) async throws -> RewindPlan {
        try await requireIdle(target)
        try Task.checkCancellation()
        let data = try await controlReply(
            target.session, "rewind_files",
            body: [
                "user_message_id": .string(target.turn.id), "dry_run": .bool(true),
            ])
        return try RewindPlan(target: target, response: data)
    }

    func rewind(_ reviewed: RewindPlan) async throws {
        let target = reviewed.target
        guard try await previewRewind(target) == reviewed else {
            throw BackendError.invalid("The checkpoint changed. Preview it again before restoring files.")
        }
        // The service's token covers the patch, not the process that created it.
        try await requireIdle(target)
        try Task.checkCancellation()
        do {
            let response = try await controlReply(
                target.session, "rewind_files",
                body: [
                    "user_message_id": .string(target.turn.id), "dry_run": .bool(false),
                    "previewToken": .string(reviewed.token),
                ])
            guard let applied = try? RewindPlan(target: target, response: response), applied == reviewed else {
                throw BackendError.uncertainRewind
            }
        } catch BackendError.rejected(409, "cli_error", _), BackendError.uncertain, is CancellationError {
            // Git may have succeeded before the service failed to retire the checkpoint.
            throw BackendError.uncertainRewind
        }
    }

    func patch(_ id: String, changes: [String: JSON]) async throws {
        _ = try await request(sessionPath(id), method: "PATCH", body: JSONEncoder().encode(changes))
    }

    func connect() throws {
        disconnect()
        guard let base, let port = base.port, let url = URL(string: "ws://127.0.0.1:\(port)/api/ws"),
            let names = cookies?.cookies(for: base), names.contains(where: { $0.name == "exui_session" })
        else { throw BackendError.revoked }
        var request = URLRequest(url: url)
        request.httpShouldHandleCookies = false
        request.allHTTPHeaderFields = HTTPCookie.requestHeaderFields(with: names)
        request.setValue(base.absoluteString, forHTTPHeaderField: "Origin")
        let task = transport.webSocketTask(with: request)
        // Rust can echo ten 5 MiB images as base64 in a single CLI event.
        task.maximumMessageSize = 80 * 1024 * 1024
        socket = task
        task.resume()
    }

    func disconnect() {
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        subscribed = nil
    }

    func receive() async throws -> Frame {
        guard let socket else { throw BackendError.offline }
        let data: Data
        switch try await socket.receive() {
        case .string(let text): data = Data(text.utf8)
        case .data(let bytes): data = bytes
        @unknown default: throw BackendError.invalidResponse
        }
        guard socket === self.socket else { throw CancellationError() }
        do { return try JSONDecoder().decode(Frame.self, from: data) } catch { throw BackendError.invalidResponse }
    }

    func subscribe(_ id: String?, generation: Int64) async throws {
        guard let socket else { throw BackendError.offline }
        guard generation > lastSubscription else { return }
        lastSubscription = generation
        let previous = subscribed
        subscribed = id
        if let previous, previous != id {
            try await socket.send(
                .string(JSON.object(["type": .string("unsubscribe"), "sessionId": .string(previous)]).formatted))
        }
        guard let id, lastSubscription == generation, subscribed == id, socket === self.socket else { return }
        let subscription = JSON.object([
            "type": .string("subscribe"), "sessionId": .string(id),
            "subscriptionId": .integer(generation),
        ])
        try await socket.send(.string(subscription.formatted))
    }

    func ping() async throws {
        guard let socket else { throw BackendError.offline }
        try await socket.send(.string(#"{"type":"ping"}"#))
    }
}
