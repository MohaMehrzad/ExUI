import Foundation

/// A team reply has independent model output, lead assessment and user feedback.
/// The backend may extend its report without changing the chat record.
struct TeamReview: Sendable, Equatable {
    let run: JSON

    init(_ run: JSON) { self.run = run }
    var assignments: [JSON] { run["agents"].items }
    var warnings: [String] { run["warnings"].items.compactMap(\.text) }
    var files: [String] { run["sharedFiles"].items.compactMap(\.text) }
    var memory: [String] { run["memory"].items.compactMap(\.text) }
    var finished: Bool { run["finishedAt"].int != nil }
    var direct: Bool { run["options"]["directChat"] == .bool(true) }
    var answer: String? {
        guard let value = run["answer"].text, !value.isEmpty else { return nil }
        return value
    }

    var lead: String {
        if run["options"]["workspaceOnly"] == .bool(true) { return run["executor"].text ?? "Workspace" }
        switch run["options"]["lead"].text {
        case "astra": return "Astra 6.3"
        case "neon": return "Neon XHigh"
        default: return "Agent team"
        }
    }

    var phase: String {
        switch run["phase"].text {
        case "planning": "Assigning work"
        case "delegating": "Specialists working"
        case "executing": "Working in the project"
        case "reviewing": "Reviewing the result"
        case "complete": "Complete"
        case "partial": "Partial result"
        case "failed": "Failed"
        case "stopped": "Stopped"
        default: "Team progress"
        }
    }

    var progress: String {
        if assignments.isEmpty { return "No specialists assigned" }
        let completed = assignments.filter { $0["state"].text == "done" }.count
        return "\(completed) of \(assignments.count) completed"
    }

    static func state(_ agent: JSON) -> String {
        if agent["state"].text == "blocked", !agent["evidence"].items.isEmpty,
            agent["role"].text == "review" || agent["stage"].text == "review"
        {
            return "Changes requested"
        }
        if agent["state"].text == "waiting" { return "Queued" }
        return agent["state"].text?.capitalized ?? "Pending"
    }

    func sameRun(as other: Self) -> Bool {
        let uuid = run["clientUuid"].text ?? ""
        guard uuid == (other.run["clientUuid"].text ?? "") else { return false }
        if uuid.isEmpty {
            // Older stored reviews have no client UUID. Both persisted keys
            // are required and are only compared within one session.
            return ["turnId", "messageId"].allSatisfy {
                run[$0].text?.isEmpty == false && run[$0] == other.run[$0]
            }
        }
        for key in ["turnId", "messageId"] {
            if let a = run[key].text, let b = other.run[key].text, a != b { return false }
        }
        return true
    }

    func newer(than other: Self) -> Bool {
        guard sameRun(as: other) else { return false }
        let revision = run["revision"].int ?? 0
        let prior = other.run["revision"].int ?? 0
        if revision != prior { return revision > prior }
        if finished != other.finished { return finished }
        return run["phase"].text == "complete" && other.run["phase"].text == "partial"
    }

    func canRate(_ agent: JSON) -> Bool {
        guard finished, run["turnId"].text?.isEmpty == false, run["messageId"].text?.isEmpty == false,
            let model = agent["model"].text, !model.isEmpty, agent["state"].text == "done",
            assignments.contains(agent)
        else { return false }
        let id = agent["id"].text
        return assignments.filter {
            $0["model"].text == model && $0["state"].text == "done" && (id == nil || $0["id"].text == id)
        }.count == 1
    }

    func rating(_ agent: JSON, helpful: Bool?) throws -> [String: JSON] {
        guard canRate(agent) else { throw BackendError.invalid("Choose a finished specialist report.") }
        var fields = [
            "turnId": run["turnId"], "messageId": run["messageId"], "model": agent["model"],
            "helpful": helpful.map(JSON.bool) ?? .null,
        ]
        if agent["id"].text != nil { fields["taskId"] = agent["id"] }
        return fields
    }
}

extension Message {
    var review: TeamReview? { team.map(TeamReview.init) }
    var visibleText: String { role == .assistant ? (review?.answer ?? text) : text }

    mutating func retainReview(_ prior: TeamReview) {
        guard prior.run["messageId"].text == id, let turnID, prior.run["turnId"].text == turnID else { return }
        if let review, !prior.newer(than: review) { return }
        team = prior.run
    }
}

extension Conversation {
    func latest(_ review: TeamReview) -> TeamReview {
        var newest = review
        if let current = team.map(TeamReview.init), current.sameRun(as: review) {
            // Ordered live phases can all have revision zero. Revisions
            // distinguish saved replacements and feedback, not live progress.
            if current.newer(than: review) || (!review.finished && !review.newer(than: current)) {
                newest = current
            }
        }
        let saved: TeamReview?
        if let id = newest.run["messageId"].text {
            saved = rows.first(where: { $0.id == id })?.review
        } else {
            saved = rows.last(where: { $0.review?.sameRun(as: newest) == true })?.review
        }
        if let saved, saved.newer(than: newest) { newest = saved }
        return newest
    }

    mutating func applyReview(_ update: TeamReview) {
        if let active = team.map(TeamReview.init), update.newer(than: active) { team = update.run }
        guard let id = update.run["messageId"].text, let index = rows.firstIndex(where: { $0.id == id }),
            let old = rows[index].review, update.newer(than: old)
        else { return }
        rows[index].team = update.run
    }
}
