import Foundation

/// Keep tool details separate from the message text used for export, rewind and delivery.
enum ToolPart: Sendable, Equatable {
    case prose(Message.Role, String)
    case call(id: String?, name: String, input: JSON, decision: String?)
    case result(id: String?, output: ToolOutput)
}

struct ToolOutput: Sendable, Equatable {
    /// The result can be in a different record from the tool's input.
    struct Reference: Sendable, Hashable {
        let location: Transcript.ID
        let key: String?
        let turn: String?

        func recordComponent() throws -> String {
            let id = location.message
            // The service embeds provider IDs (including periods) in some record IDs.
            guard id != ".", id != "..", id.wholeMatch(of: /[A-Za-z0-9_.:-]{1,512}/) != nil else {
                throw BackendError.invalid("Invalid output identifier.")
            }
            return id
        }

        func resolve(_ record: JSON, session: String) throws -> ToolOutput {
            let blocks = record["message"]["content"].items
            guard record["uuid"].text == location.message, record["type"].text == "user",
                record["sessionId"].text.map({ $0 == session }) ?? true,
                record["turnId"].text == turn, record["parent_tool_use_id"].text == nil,
                record["isMeta"] != .bool(true), record["stale"] != .bool(true),
                blocks.indices.contains(location.part)
            else { throw BackendError.invalidResponse }
            let block = blocks[location.part]
            guard block["type"].text == "tool_result", block["tool_use_id"].text == key,
                block["truncated"] != .bool(true)
            else { throw BackendError.invalidResponse }
            return ToolOutput(block)
        }
    }

    let text: String
    let exitCode: Int?
    let status: String?
    let failed: Bool
    let preview: Reference?

    var outcome: String? {
        if let exitCode { return failed && exitCode == 0 ? "Failed · Exit 0" : "Exit \(exitCode)" }
        if failed {
            switch status?.lowercased() {
            case "declined", "denied", "rejected": return status?.capitalized
            case "canceled", "cancelled": return "Cancelled"
            default: return "Failed"
            }
        }
        return status?.capitalized
    }

    init(_ block: JSON, location: Transcript.ID? = nil, turn: String? = nil) {
        preview =
            block["truncated"] == .bool(true)
            ? location.map { Reference(location: $0, key: block["tool_use_id"].text, turn: turn) } : nil
        exitCode = block["exitCode"].int ?? block["exit_code"].int
        status = block["status"].text
        failed =
            block["is_error"] == .bool(true) || (exitCode ?? 0) != 0
            || ["failed", "error", "declined", "denied", "cancelled", "canceled", "rejected"].contains(
                status?.lowercased())
        switch block["content"] {
        case .null: text = ""
        case .array(let parts):
            text = parts.map {
                if $0["type"].text == "image" { return "Image attachment" }
                return $0["text"].text ?? $0.formatted
            }.joined(separator: "\n")
        case let value: text = value.formatted
        }
    }
}

struct ToolStep: Identifiable, Sendable {
    let id: Transcript.ID
    let name: String?
    let input: JSON
    var output: ToolOutput?

    enum Kind: String, CaseIterable {
        case command, search, read, edit, agent, plan, tool, result

        func label(_ count: Int) -> String {
            let noun = count == 1 ? rawValue : rawValue + (self == .search ? "es" : "s")
            return "\(count) \(noun)"
        }
    }

    var kind: Kind {
        switch name {
        case "Bash", "exec_command", "shell", "shell_command": .command
        case "WebSearch", "WebFetch", "Grep", "Glob": .search
        case "Read": .read
        case "Write", "Edit", "MultiEdit", "NotebookEdit", "FileChange": .edit
        case "Task", "Agent": .agent
        case "TodoWrite", "ExitPlanMode": .plan
        case nil: .result
        default: .tool
        }
    }

    var title: String {
        switch name {
        case "WebSearch": "Web search"
        case "WebFetch": "Open page"
        case "Bash", "exec_command", "shell", "shell_command": "Command"
        case "TodoWrite": "Update plan"
        case "ExitPlanMode": "Review plan"
        case "AskUserQuestion": "Question"
        case "MultiEdit": "Edit"
        case nil: "Unmatched result"
        case let name?:
            name.hasPrefix("mcp__")
                ? name.dropFirst(5).components(separatedBy: "__").map {
                    $0.replacingOccurrences(of: "_", with: " ").capitalized
                }.joined(separator: " · ")
                : name
        }
    }

    var command: String? {
        guard kind == .command else { return nil }
        return input["command"].text ?? input["cmd"].text
    }

    var path: String? { input["file_path"].text ?? input["notebook_path"].text }

    enum Presentation {
        case snippet(title: String, content: String, language: String)
        case edits(path: String, items: [SessionChanges.Edit])
        case raw
    }

    var presentation: Presentation {
        if let command { return .snippet(title: "Command", content: command, language: "shell") }
        if let path, let name, kind == .edit {
            let edits = SessionChanges.Edit.snippets(tool: name, input: input)
            if !edits.isEmpty { return .edits(path: path, items: edits) }
        }
        if kind == .read, let path { return .snippet(title: "File", content: path, language: "text") }
        if kind == .search, let query = input["query"].text ?? input["pattern"].text ?? input["url"].text {
            return .snippet(title: "Search", content: query, language: "text")
        }
        if kind == .agent, let prompt = input["prompt"].text ?? input["description"].text {
            return .snippet(title: "Assignment", content: prompt, language: "text")
        }
        if name == "ExitPlanMode", let plan = input["plan"].text {
            return .snippet(title: "Plan", content: plan, language: "text")
        }
        return .raw
    }

    /// Only shown inside the disclosure. Keep raw inputs out of the collapsed summary.
    var preview: String? {
        let value =
            command ?? input["query"].text ?? path ?? input["description"].text
            ?? input["pattern"].text ?? input["url"].text
        return value.map { $0.prefix(240).split(whereSeparator: \.isWhitespace).joined(separator: " ") }
    }
}

/// A presentation-only projection. Saved records retain their identities and order.
/// Match parallel calls by ID, even when their replies arrive after commentary.
struct Transcript: Sendable {
    struct ID: Hashable, Sendable {
        let message: String
        let part: Int
    }

    struct Entry: Identifiable, Sendable {
        let id: ID
        var message: Message?
        var steps = [ToolStep]()
        var report: TeamReview?
    }

    let entries: [Entry]

    init(_ messages: [Message]) {
        var lines: [Entry] = []
        var turn: String?
        var group: Int?
        var pending = [String: (line: Int, step: Int)]()
        var ambiguous = Set<String>()

        func appendStep(_ step: ToolStep, callID: String?) {
            if group == nil {
                group = lines.count
                lines.append(Entry(id: step.id))
            }
            guard let group else { return }
            if let callID, !callID.isEmpty {
                if pending[callID] != nil {
                    // Never guess which call a duplicated identifier refers to.
                    ambiguous.insert(callID)
                    pending[callID] = nil
                } else if !ambiguous.contains(callID) {
                    pending[callID] = (group, lines[group].steps.count)
                }
            }
            lines[group].steps.append(step)
        }

        for row in messages {
            if row.role == .user { group = nil }
            if (row.role == .user && row.turnID == nil) || (row.turnID != nil && row.turnID != turn) {
                group = nil
                turn = row.turnID ?? row.id
                pending.removeAll(keepingCapacity: true)
                ambiguous.removeAll(keepingCapacity: true)
            }
            if row.toolParts.isEmpty {
                group = nil
                lines.append(Entry(id: ID(message: row.id, part: 0), message: row))
            } else {
                var review = row.review
                for (index, part) in row.toolParts.enumerated() {
                    let id = ID(message: row.id, part: index)
                    switch part {
                    case .prose(let role, let text):
                        group = nil
                        var fragment = Message(fragmentOf: row, role: role, text: text)
                        if role == .assistant, let current = review {
                            fragment.team = current.run
                            review = nil
                        }
                        lines.append(Entry(id: id, message: fragment))
                    case .call(let key, let name, let input, let decision):
                        let fallback = decision.map { ToolOutput(.object(["status": .string($0)])) }
                        appendStep(ToolStep(id: id, name: name, input: input, output: fallback), callID: key)
                    case .result(let key, let output):
                        if let key, let position = pending.removeValue(forKey: key) {
                            lines[position.line].steps[position.step].output = output
                        } else {
                            appendStep(ToolStep(id: id, name: nil, input: .null, output: output), callID: nil)
                        }
                    }
                }
                if !row.pictures.isEmpty {
                    group = nil
                    let id = ID(message: row.id, part: row.toolParts.count)
                    lines.append(Entry(id: id, message: Message(fragmentOf: row, role: .user, text: "")))
                }
            }
            if let review = row.review, !review.direct || !review.warnings.isEmpty {
                group = nil
                lines.append(Entry(id: ID(message: row.id, part: -1), report: review))
            }
        }
        entries = lines
    }
}
