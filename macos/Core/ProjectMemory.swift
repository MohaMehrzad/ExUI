import Foundation

struct ProjectMemory: Decodable, Sendable {
    enum Status: String, Decodable, Sendable {
        case current, stale, suspect, expired
        var label: String {
            switch self {
            case .current: "Current"
            case .stale: "Source changed"
            case .suspect: "Related file changed"
            case .expired: "Expired"
            }
        }
    }

    struct Entry: Decodable, Identifiable, Sendable {
        let id, text: String
        let revision, expiresAt: Int64
        let status: Status
        let anchor: String?
        let dependencies: [String]
        let includeSource: Bool
        let sourceDigest: String?
        var expiration: Date { Date(timeIntervalSince1970: Double(expiresAt) / 1000) }
    }

    let scope: String
    let revision: Int64
    let chatgpt, antigravity: Bool
    let entries: [Entry]
    var shared: Bool { chatgpt && antigravity }
    private var ids: Set<String> { Set(entries.map(\.id)) }
    var validEntries: Bool {
        entries.count <= 64
            && entries.allSatisfy { !$0.id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            && ids.count == entries.count
    }

    struct Context: Sendable, Equatable {
        let project, scope: String
        let revision: Int64
        var ids = Set<String>()
        var chatgpt = false
        var antigravity = false
    }

    func context(for project: String) -> Context {
        Context(
            project: project, scope: scope, revision: revision, ids: ids, chatgpt: chatgpt,
            antigravity: antigravity)
    }

    struct Preview: Sendable, Equatable {
        struct Contents: Decodable, Sendable, Equatable {
            let text, digest: String
        }
        let context: Context
        let path: String
        let contents: Contents
    }

    enum Change: Sendable {
        case sharing(Bool)
        case save(MemoryDraft)
        case remove(String)

        func body(for context: Context) throws -> [String: JSON] {
            var body: [String: JSON] = ["expectedRevision": .integer(context.revision)]
            switch self {
            case .sharing(let enabled):
                body["action"] = .string("policy")
                body["chatgpt"] = .bool(enabled)
                body["antigravity"] = .bool(enabled)
            case .remove(let id):
                guard !id.isEmpty else { throw BackendError.invalidResponse }
                body["action"] = .string("delete")
                body["id"] = .string(id)
            case .save(let draft):
                guard draft.context == context else { throw BackendError.invalid("Review this project again.") }
                if let problem = draft.issue { throw BackendError.invalid(problem) }
                body["action"] = .string("save")
                if let id = draft.id { body["id"] = .string(id) }
                body["text"] = .string(draft.note)
                body["anchor"] = draft.anchor.isEmpty ? .null : .string(draft.anchor)
                body["dependencies"] = .array(draft.dependencies.map(JSON.string))
                body["includeSource"] = .bool(draft.includeSource)
                if draft.includeSource, let digest = draft.preview?.contents.digest {
                    body["sourceDigest"] = .string(digest)
                }
            }
            return body
        }

        func matches(_ result: ProjectMemory, in context: Context) -> Bool {
            guard result.validEntries, result.scope == context.scope, context.revision < Int64.max,
                result.revision == context.revision + 1
            else { return false }
            switch self {
            case .sharing(let allowed):
                return result.chatgpt == allowed && result.antigravity == allowed && result.ids == context.ids
            case .remove(let id):
                return context.ids.contains(id) && result.ids == context.ids.subtracting([id])
                    && result.chatgpt == context.chatgpt && result.antigravity == context.antigravity
            case .save(let draft):
                guard result.chatgpt == context.chatgpt && result.antigravity == context.antigravity else {
                    return false
                }
                if let id = draft.id {
                    guard result.ids == context.ids, context.ids.contains(id) else { return false }
                } else {
                    guard result.ids.isSuperset(of: context.ids), result.ids.count == context.ids.count + 1 else {
                        return false
                    }
                }
                return result.entries.contains {
                    (draft.id == nil ? !context.ids.contains($0.id) : $0.id == draft.id)
                        && $0.revision == result.revision
                        && $0.text == draft.note && ($0.anchor ?? "") == draft.anchor
                        && $0.dependencies == draft.dependencies && $0.includeSource == draft.includeSource
                        && (!draft.includeSource || $0.sourceDigest == draft.preview?.contents.digest)
                }
            }
        }
    }
}

/// Bound to the checkout and revision at the start of editing. Source approvals
/// are valid for one preview only, including when re-approving an existing note.
struct MemoryDraft: Sendable {
    let context: ProjectMemory.Context
    let id: String?
    var text, related: String
    var source: String { didSet { clearPreview() } }
    var includeSource: Bool { didSet { clearPreview() } }
    private(set) var preview: ProjectMemory.Preview?
    var approved = false

    init(context: ProjectMemory.Context, entry: ProjectMemory.Entry? = nil) {
        self.context = context
        id = entry?.id
        text = entry?.text ?? ""
        related = entry?.dependencies.joined(separator: "\n") ?? ""
        source = entry?.anchor ?? ""
        includeSource = entry?.includeSource == true
    }

    var note: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    var anchor: String { source.trimmingCharacters(in: .whitespacesAndNewlines) }
    var dependencies: [String] {
        related.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter {
            !$0.isEmpty
        }
    }

    static func validPath(_ value: String) -> Bool {
        !value.isEmpty && value.utf8.count <= 512 && !value.contains("\\")
            && value.rangeOfCharacter(from: .controlCharacters) == nil
            && value.split(separator: "/", omittingEmptySubsequences: false).allSatisfy {
                !$0.isEmpty && !$0.hasPrefix(".")
            }
    }

    var issue: String? {
        if note.isEmpty { return "Enter a project fact or decision." }
        if note.utf8.count > 2000 { return "Keep the note within 2,000 bytes." }
        if anchor.isEmpty && (!dependencies.isEmpty || includeSource) { return "Choose a source file first." }
        let paths = (anchor.isEmpty ? [] : [anchor]) + dependencies
        if !paths.allSatisfy(Self.validPath) { return "Use project-relative paths without hidden folders." }
        if dependencies.count > 3 || Set(paths).count != paths.count {
            return "Use one source and up to three different related files."
        }
        if includeSource && (!approved || preview == nil) { return "Preview and approve the current source text." }
        return nil
    }

    mutating func clearPreview() {
        preview = nil
        approved = false
    }

    mutating func bind(_ candidate: ProjectMemory.Preview) {
        clearPreview()
        if includeSource && candidate.context == context && candidate.path == anchor
            && !candidate.contents.digest.isEmpty
        {
            preview = candidate
        }
    }
}
