import Foundation

// The Rust API leaves CLI records, tool arguments and provider-specific answers untyped.
enum JSON: Codable, Sendable, Equatable {
    case string(String)
    case number(Double)
    case integer(Int64)
    case bool(Bool)
    case object([String: JSON])
    case array([JSON])
    case null

    init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() {
            self = .null
        } else if let v = try? value.decode(String.self) {
            self = .string(v)
        } else if let v = try? value.decode(Bool.self) {
            self = .bool(v)
        } else if let v = try? value.decode(Int64.self) {
            self = .integer(v)
        } else if let v = try? value.decode(Double.self) {
            self = .number(v)
        } else if let v = try? value.decode([String: JSON].self) {
            self = .object(v)
        } else {
            self = .array(try value.decode([JSON].self))
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .string(let v): try c.encode(v)
        case .number(let v): try c.encode(v)
        case .integer(let v): try c.encode(v)
        case .bool(let v): try c.encode(v)
        case .object(let v): try c.encode(v)
        case .array(let v): try c.encode(v)
        case .null: try c.encodeNil()
        }
    }

    var text: String? {
        if case .string(let v) = self { return v }
        return nil
    }
    var int: Int? {
        if case .integer(let v) = self { return Int(exactly: v) }
        return nil
    }
    var items: [JSON] {
        if case .array(let v) = self { return v }
        return []
    }
    var fields: [String: JSON] {
        if case .object(let v) = self { return v }
        return [:]
    }
    subscript(_ key: String) -> JSON { fields[key] ?? .null }

    var formatted: String {
        if let text { return text }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        guard let data = try? encoder.encode(self) else { return "Unable to display this value." }
        return String(decoding: data, as: UTF8.self)
    }
}

struct Identity: Decodable, Sendable {
    let can: [String]
    let version: String
    let remote: Bool
    let buildId: String
    var canAllowFullAccess: Bool { !remote && can.contains("session_mode") }

    var supportsSubscriptions: Bool {
        let parts = version.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 3, parts[0] == "0", parts[1] == "5", let patch = UInt(parts[2]) else { return false }
        return patch >= 6
    }
}

struct Workspace: Decodable, Sendable, Identifiable {
    let path, name: String
    let trusted, exists, pinned: Bool
    var id: String { path }
}

struct LiveStatus: Decodable, Sendable {
    let sessionId, cwd, state, kind: String
    let title: String?
    var busy: Bool { ["running", "starting", "awaiting_input", "stopping"].contains(state) }
}

struct Session: Decodable, Sendable, Identifiable {
    let sessionId: String
    let title: String
    let cwd, updatedAt, model: String?
    let pinned, archived, external: Bool
    var live: LiveStatus?
    var forkedFrom: String?
    var id: String { sessionId }
    var name: String { title.isEmpty ? "New session" : title }
    var folder: String { cwd.map { URL(filePath: $0).lastPathComponent } ?? "Unknown folder" }
    var updated: Date? {
        guard let updatedAt else { return nil }
        return (try? Date(updatedAt, strategy: .iso8601.time(includingFractionalSeconds: true)))
            ?? (try? Date(updatedAt, strategy: .iso8601))
    }
    var active: Bool { external || live?.busy == true }
    var stateLabel: String {
        if external { return "In your terminal" }
        switch live?.state {
        case "awaiting_input": return "Needs you"
        case "running": return "Working"
        case "starting": return "Starting"
        case "stopping": return "Stopping"
        case "idle": return "Ready"
        default: return "Saved"
        }
    }
    static func from(_ status: LiveStatus) -> Self {
        Session(
            sessionId: status.sessionId, title: status.title ?? "New session", cwd: status.cwd,
            updatedAt: nil, model: nil, pinned: false, archived: false, external: false, live: status)
    }
}

struct SessionGroup: Identifiable {
    let id: String
    var name: String
    let sessions: [Session]
    static func grouped(_ list: [Session], in folders: [Workspace]) -> [Self] {
        let pinned = Set(folders.filter(\.pinned).map(\.path))
        var groups = Dictionary(grouping: list, by: { $0.cwd ?? "" }).compactMap { path, all -> Self? in
            let rows = all.filter { !$0.active }
            guard let first = rows.first else { return nil }
            return Self(id: path, name: first.folder, sessions: rows)
        }
        let duplicates = Dictionary(grouping: groups, by: \.name)
        for i in groups.indices where (duplicates[groups[i].name]?.count ?? 0) > 1 {
            let parts = groups[i].id.split(separator: "/")
            groups[i].name = parts.suffix(2).joined(separator: "/")
        }
        let latest = Dictionary(grouping: list, by: { $0.cwd ?? "" }).mapValues {
            $0.compactMap(\.updatedAt).max() ?? ""
        }
        return groups.sorted {
            if pinned.contains($0.id) != pinned.contains($1.id) { return pinned.contains($0.id) }
            if latest[$0.id] != latest[$1.id] { return latest[$0.id, default: ""] > latest[$1.id, default: ""] }
            return $0.id < $1.id
        }
    }
}

enum BoardLane: String, CaseIterable, Identifiable {
    case needs = "Needs you"
    case working = "Working"
    case terminal = "In your terminal"
    case recent = "Recently done"
    var id: Self { self }
    func sessions(_ rows: [Session], now: Date) -> [Session] {
        let matches = rows.filter { row in
            if row.live?.state == "awaiting_input" { return self == .needs }
            if row.live?.busy == true { return self == .working }
            if row.external { return self == .terminal }
            guard let date = row.updated else { return false }
            return self == .recent && now.timeIntervalSince(date) <= 48 * 3600
        }
        return self == .recent ? Array(matches.prefix(12)) : matches
    }
}

struct Usage: Decodable, Sendable {
    struct Window: Decodable, Sendable {
        let utilization, resetsAt, observedAt: Double?
        let windowDurationMins: Int?

        private enum CodingKeys: String, CodingKey {
            case utilization, observedAt, windowDurationMins
            case resetsAt = "resets_at"
        }
    }
    struct Reading: Identifiable {
        let id, label: String
        let used: Double
        let reset, estimatedLimit: Date?
    }
    let observedAt: Double?
    let refreshFailed, rateLimitsAvailable: Bool?
    let rateLimits: [String: Window?]?

    private enum CodingKeys: String, CodingKey {
        case observedAt, refreshFailed
        case rateLimitsAvailable = "rate_limits_available"
        case rateLimits = "rate_limits"
    }

    func readings(now: Date) -> [Reading] {
        guard rateLimitsAvailable == true, refreshFailed != true else { return [] }
        return ["primary", "secondary"].compactMap { key in
            guard let w = rateLimits?[key] ?? nil, let used = w.utilization, (0...100).contains(used) else {
                return nil
            }
            let reset = w.resetsAt.flatMap { $0 > 0 && $0 < 1e11 ? Date(timeIntervalSince1970: $0) : nil }
            if let reset, reset <= now { return nil }
            let mins = w.windowDurationMins ?? 0
            let label =
                switch mins {
                case 10080: "Weekly"
                case 1440: "Daily"
                case 1...: mins % 60 == 0 ? "\(mins / 60)h" : "\(mins)m"
                default: key.capitalized
                }
            var estimate: Date?
            if let reset, let stamp = w.observedAt ?? observedAt, used > 0, used < 100, mins > 0 {
                let seen = Date(timeIntervalSince1970: stamp / 1000)
                let start = reset.addingTimeInterval(-Double(mins) * 60)
                let elapsed = seen.timeIntervalSince(start)
                let projected = start.addingTimeInterval(elapsed * 100 / used)
                if (-60...90).contains(now.timeIntervalSince(seen)), elapsed >= 60, projected < reset,
                    projected > now
                {
                    estimate = projected
                }
            }
            return Reading(id: key, label: label, used: used, reset: reset, estimatedLimit: estimate)
        }
    }
}

struct ModelCatalog: Decodable, Sendable {
    struct Choice: Decodable, Identifiable, Sendable {
        let value, displayName: String
        let resolvedModel: String?
        let supportedEffortLevels: [String]?
        let supportsEffort, isDefault: Bool?
        var id: String { value }
        var levels: [String] {
            guard supportsEffort != false else { return [] }
            var seen = Set<String>()
            return (supportedEffortLevels ?? []).filter {
                $0.wholeMatch(of: /[a-z][a-z0-9_-]{0,63}/) != nil && seen.insert($0).inserted
            }
        }
        var direct: Bool {
            guard value.wholeMatch(of: /(?:gpt|gemini|claude-opus|claude-sonnet)-[a-zA-Z0-9._-]{1,120}/) != nil
            else {
                return false
            }
            if value.hasPrefix("gpt-") { return resolvedModel == nil || resolvedModel == value }
            return !value.lowercased().split(whereSeparator: { "-_.".contains($0) }).contains("orchestrator")
        }
    }
    let models: [Choice]
    let configuredModel: String?
}

struct TeamCatalog: Decodable, Sendable {
    struct Quota: Decodable, Sendable {
        let name: String
        let remaining: Int
    }
    struct Google: Decodable, Sendable {
        let models: [ModelCatalog.Choice]
        let installed: Bool
        let error: String?
        let limits, claudeLimits: [Quota]
    }
    let google: Google
    let astra, neon: String
    let maxWorkers: Int
}

struct Launch: Encodable, Sendable, Equatable {
    static let fullAccess = "bypassPermissions"
    var permissionMode = "default"
    var model, effort: String?
    let addDirs: [String] = []
    var usesFullAccess: Bool { permissionMode == Self.fullAccess }
}

struct Team: Codable, Sendable, Equatable {
    struct Executor: Codable, Sendable, Equatable {
        let model: String
        var effort: String?
    }
    var lead: String
    var limit: Int
    var workers: [String] = []
    var shareMentions = false
    var efforts: [String: String]?
    var fallback, shareChanges: Bool?
    var maxCalls: Int?
    var roleIds: [String]?
    var workspace: Executor?
    var workspaceOnly, directChat: Bool?
    static func direct(_ id: String, effort: String?) -> Self {
        Team(
            lead: "neon", limit: 1,
            workspace: Executor(model: id, effort: effort), workspaceOnly: true, directChat: true)
    }
}

struct Picture: Encodable, Sendable, Identifiable, Equatable {
    let id = UUID()
    let name, mediaType, data: String
    enum CodingKeys: String, CodingKey { case mediaType, data }
}

struct Draft: Sendable, Equatable {
    var text = ""
    var images: [Picture] = []
    var options = Launch()
    var team: Team?
    var previousDirect: Team?
    var ways = 1 {
        didSet { if ways != oldValue { resetFullAccess() } }
    }

    // Confirmation belongs to one launch, never to the serializable options or saved history.
    struct FullAccessLaunch: Sendable, Equatable {
        let id = UUID()
        let session: String?
        var folder: String?
        let ways: Int
        let previousMode: String
    }
    var fullAccessLaunch: FullAccessLaunch?

    func approvedFullAccess(session: String?, folder: String?) -> Bool {
        guard options.usesFullAccess, let approval = fullAccessLaunch else { return false }
        return approval.session == session && approval.folder == folder && approval.ways == ways
    }

    mutating func resetFullAccess() {
        guard let approval = fullAccessLaunch else { return }
        if options.usesFullAccess { options.permissionMode = approval.previousMode }
        fullAccessLaunch = nil
    }

    mutating func select(_ choice: Team?) {
        if choice?.directChat == true || choice == nil {
            previousDirect = nil
        } else if team?.directChat == true {
            previousDirect = team
        }
        team = choice
    }

    mutating func resetSharing() {
        team?.shareMentions = false
        team?.shareChanges = nil
    }
    var hasContent: Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !images.isEmpty }
    var nativeCommand: Bool {
        let command = text.split(whereSeparator: \.isWhitespace).first
        return command == "/review" || command == "/compact"
    }
    var acknowledgedAtStart: Bool {
        let command = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return images.isEmpty && (command == "/compact" || command == "/review" || command.hasPrefix("/review "))
    }

    mutating func clearSubmittedContent(matching submitted: Draft) {
        guard text == submitted.text, images.map(\.id) == submitted.images.map(\.id) else { return }
        text = ""
        images = []
    }
}

struct Submission: Identifiable, Sendable {
    let id = UUID()
    let session: String?
    let cwd: String
    let draft: Draft
    let priority: String
    var wasLive = false

    func launchOptions() throws -> Launch {
        var options = draft.options
        if session != nil && wasLive {
            // A live process owns its mode. Never silently relaunch it with write access if it exits.
            if options.permissionMode != "plan" { options.permissionMode = "dontAsk" }
        } else if options.usesFullAccess && !draft.approvedFullAccess(session: session, folder: cwd) {
            throw BackendError.invalid("Review Full access for this session in Options before sending.")
        }
        return options
    }
}

struct Started: Decodable, Sendable {
    let sessionId: String
    let messageUuid: String?
}

struct SessionExport: Decodable, Sendable {
    let fileName, markdown: String
    var suggestedName: String {
        let name = (fileName as NSString).lastPathComponent
        guard name.hasSuffix(".md"), !name.hasPrefix("."), name.utf8.count <= 220,
            !name.contains(":"), !name.contains(where: \.isNewline)
        else { return "ExUI session.md" }
        return name
    }
}

struct Pending: Decodable, Sendable, Identifiable {
    let id, kind, toolName: String
    let displayName, description, blockedPath, decisionReason: String?
    let input: JSON
    let allowOnce: Bool?
}

struct QueueItem: Decodable, Identifiable, Sendable {
    let uuid, preview, state: String
    var id: String { uuid }
}

struct Snapshot: Decodable, Sendable {
    let `init`: JSON?
    let sessionId, cwd, state: String
    let model, title, permissionMode: String?
    let startedAt, lastSeq: Int64
    let pending: [Pending]
    let queue: [QueueItem]
    let recent: [JSON]?
    let inflight: [JSON]
    let team: JSON?
}

struct TranscriptPage: Decodable, Sendable {
    let records: [JSON]
    let hasMore: Bool
    let cursor: String?
    let cursorReset: Bool?
    let model, effort, warning: String?

    func prepending(_ older: TranscriptPage) -> Self {
        if older.cursorReset == true { return older }
        return TranscriptPage(
            records: older.records + records, hasMore: older.hasMore, cursor: older.cursor,
            cursorReset: cursorReset, model: model, effort: effort, warning: warning ?? older.warning)
    }
}

struct Frame: Decodable, Sendable {
    let type: String
    let ids: [String]?
    let sessionId: String?
    let subscriptionId, epoch, seq: Int64?
    let live: [LiveStatus]?
    let status: LiveStatus?
    let snapshot: Snapshot?
    let event: Event?
    let usage: Usage?
    struct Event: Decodable, Sendable {
        let type: String
        let state, model, permissionMode, id, level: String?
        let message, run: JSON?
        let input: Pending?
        let queue: [QueueItem]?

        private enum CodingKeys: String, CodingKey {
            case type, state, model, id, level, message, run, input, queue
            case permissionMode = "permission_mode"
        }
    }
}
