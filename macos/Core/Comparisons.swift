import Foundation

struct AttemptGroup: Decodable, Sendable, Identifiable {
    let id, repo, prompt, base, status: String
    let createdAt: Double
    let kept: Int?
    let attempts: [Attempt]

    var name: String { URL(filePath: repo).lastPathComponent }
    var unfinished: Bool { ["open", "interrupted", "preparing"].contains(status) }
    var refreshable: Bool { status == "open" || status == "preparing" }
    var canDiscard: Bool { status == "open" || status == "interrupted" }
    var canChoose: Bool { status == "open" && kept == nil }

    func stillMatches(_ reviewed: AttemptGroup, for action: ComparisonAction) -> Bool {
        guard id == reviewed.id, repo == reviewed.repo, status == reviewed.status, kept == reviewed.kept,
            attempts.map(\.sessionId) == reviewed.attempts.map(\.sessionId)
        else { return false }
        switch action {
        case .keep(let number, let revision):
            return canChoose
                && reviewed.attempts.contains { $0.n == number && $0.reviewable && $0.revision == revision }
        case .discard:
            return canDiscard && attempts.map(\.revision) == reviewed.attempts.map(\.revision)
        case .cleanup(let number):
            return status == "open" && number > 0 && kept == number
        }
    }
}

struct Attempt: Decodable, Sendable, Identifiable {
    struct File: Decodable, Sendable {
        let path: String
        let added, removed: Int
    }
    let n: Int
    let sessionId, worktree, style: String
    let files: [File]
    let added, removed: Int
    let previewError, revision: String?
    var id: Int { n }
    var reviewable: Bool {
        previewError == nil && revision?.isEmpty == false && !files.isEmpty
    }
}

struct AttemptDiff: Decodable, Sendable {
    let revision, diff: String
}

enum ComparisonAction: Sendable {
    case keep(number: Int, revision: String)
    case discard
    case cleanup(number: Int)
}

struct ComparisonRequest: Encodable, Sendable {
    let cwd, text: String
    let count: Int
    let options: Launch
    let trustFolder = false

    init(_ submission: Submission) throws {
        guard submission.session == nil, !submission.wasLive, (2...4).contains(submission.draft.ways),
            submission.draft.images.isEmpty, submission.draft.team == nil,
            submission.draft.hasContent
        else {
            throw BackendError.invalid("Compare uses a text request with Codex in 2 to 4 new sessions.")
        }
        cwd = submission.cwd
        text = submission.draft.text
        count = submission.draft.ways
        var launch = try submission.launchOptions()
        // The web composer omits default mode. Rust uses acceptEdits for separate worktrees.
        if launch.permissionMode == "default" { launch.permissionMode = "acceptEdits" }
        options = launch
    }
}
