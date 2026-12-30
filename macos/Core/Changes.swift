import Foundation

/// Transcript evidence only. The service is the sole authority on what can actually be undone.
struct SessionChanges: Sendable {
    struct Turn: Identifiable, Sendable, Equatable {
        let id: String
        let label: String
        var number = 1
        var title: String { "Prompt \(number) · \(label)" }

        static func anchor(_ row: Message, number: Int) -> Self? {
            // Later steering messages share a turn ID but cannot be rewound independently.
            guard row.role == .user, row.turnID == nil || row.turnID == row.id else { return nil }
            let text = row.text.trimmingCharacters(in: .whitespacesAndNewlines)
            return Self(
                id: row.id, label: text.isEmpty ? "Image attachment" : String(text.prefix(240)), number: number)
        }
    }

    struct Edit: Sendable {
        let tool: String
        let before: String?
        let after: String

        /// Both the activity disclosure and Changes read the provider's exact snippets.
        static func snippets(tool: String, input: JSON, lastWrite: String? = nil) -> [Self] {
            switch tool {
            case "Write":
                guard let after = input["content"].text else { return [] }
                return [Self(tool: tool, before: lastWrite, after: after)]
            case "Edit", "MultiEdit":
                return (tool == "Edit" ? [input] : input["edits"].items).compactMap { part in
                    guard let before = part["old_string"].text, let after = part["new_string"].text else {
                        return nil
                    }
                    return Self(tool: tool, before: before, after: after)
                }
            case "NotebookEdit":
                guard let after = input["new_source"].text else { return [] }
                return [Self(tool: tool, before: nil, after: after)]
            default: return []
            }
        }
    }

    struct File: Identifiable, Sendable {
        let id: String
        var edits: [Edit]

        func displayPath(in folder: String?) -> String {
            guard let folder else { return id }
            let prefix = folder.hasSuffix("/") ? folder : folder + "/"
            return id.hasPrefix(prefix) ? String(id.dropFirst(prefix.count)) : id
        }
    }

    private struct Call: Hashable {
        let turn: String?
        let id: String
    }

    private(set) var turns = [Turn]()
    private(set) var files = [File]()
    private(set) var failed = 0

    init(rows: [Message]) {
        var turn: String?
        var seen = Set<String>()
        var pending = [Call: JSON]()
        var indices = [String: Int]()
        var writes = [String: String]()
        for row in rows {
            if row.role == .user {
                turn = row.turnID ?? row.id
                if let anchor = Turn.anchor(row, number: turns.count + 1), seen.insert(anchor.id).inserted {
                    turns.append(anchor)
                }
            }
            for block in row.editEvidence {
                let scope = row.turnID ?? turn
                if block["type"].text == "tool_use", let id = block["id"].text, !id.isEmpty {
                    pending[Call(turn: scope, id: id)] = block
                    continue
                }
                guard let resultID = block["tool_use_id"].text,
                    let call = pending.removeValue(forKey: Call(turn: scope, id: resultID)),
                    let tool = call["name"].text
                else { continue }
                if block["is_error"] == .bool(true) {
                    failed += 1
                    continue
                }
                let input = call["input"]
                guard let path = input["file_path"].text ?? input["notebook_path"].text, !path.isEmpty else {
                    continue
                }
                let edits = Edit.snippets(tool: tool, input: input, lastWrite: writes[path])
                if tool == "Write", let after = edits.first?.after { writes[path] = after }
                if tool == "Edit" || tool == "MultiEdit" { writes[path] = nil }
                guard !edits.isEmpty else { continue }
                if let index = indices[path] {
                    files[index].edits.append(contentsOf: edits)
                } else {
                    indices[path] = files.count
                    files.append(File(id: path, edits: edits))
                }
            }
        }
    }
}

struct RewindTarget: Sendable, Equatable {
    let session: String
    let epoch: Int64
    let turn: SessionChanges.Turn
}

struct RewindPlan: Sendable, Equatable {
    let target: RewindTarget
    let files: [String]
    let insertions, deletions: Int
    let token: String

    init(target: RewindTarget, response: Data) throws {
        struct Reply: Decodable {
            let canRewind: Bool
            let error, previewToken: String?
            let filesChanged: [String]?
            let insertions, deletions: Int?
        }
        guard let reply = try? JSONDecoder().decode(Reply.self, from: response) else {
            throw BackendError.invalidResponse
        }
        guard reply.canRewind else {
            throw BackendError.invalid(reply.error ?? "There is no checkpoint for this prompt.")
        }
        guard let token = reply.previewToken, !token.isEmpty,
            let files = reply.filesChanged, !files.isEmpty,
            Set(files).count == files.count,
            files.allSatisfy({ !$0.isEmpty && !$0.contains("\n") && !$0.contains("\r") }),
            let insertions = reply.insertions, insertions >= 0,
            let deletions = reply.deletions, deletions >= 0
        else {
            throw BackendError.invalid("The service didn’t provide a complete rewind preview.")
        }
        self.target = target
        self.files = files
        self.insertions = insertions
        self.deletions = deletions
        self.token = token
    }
}
