import Foundation

struct Message: Identifiable, Sendable, Equatable {
    enum Role: String { case user, assistant, tool, note }
    let id: String
    let role: Role
    let text: String
    var heading: String?
    var pictures: [Picture] = []
    var clientID: String?
    var turnID: String?
    private(set) var editEvidence: [JSON] = []
    private(set) var toolParts: [ToolPart] = []
    var team: JSON?
    var failed = false

    init(fragmentOf row: Self, role: Role, text: String) {
        id = row.id
        turnID = row.turnID
        self.role = role
        self.text = text
        if text.isEmpty { pictures = row.pictures }
    }

    init?(record row: JSON) {
        guard let uuid = row["uuid"].text, !uuid.isEmpty, row["parent_tool_use_id"].text == nil,
            row["isMeta"] != .bool(true), row["stale"] != .bool(true)
        else { return nil }
        id = uuid
        clientID = row["clientUuid"].text
        turnID = row["turnId"].text ?? row["team"]["turnId"].text
        let content = row["message"]["content"]
        if row["type"].text == "system" {
            guard ["informational", "compact_boundary", "local_command"].contains(row["subtype"].text),
                let note = row["content"].text
            else { return nil }
            role = .note
            text = note
            return
        }
        guard let type = row["type"].text, type == "user" || type == "assistant" else { return nil }
        var parts = [String]()
        var tool: String?
        let speaker: Role = type == "user" ? .user : .assistant
        if let text = content.text { parts.append(text) }
        for (index, block) in content.items.enumerated() {
            switch block["type"].text {
            case "text":
                if let text = block["text"].text {
                    parts.append(text)
                    if !text.isEmpty { toolParts.append(.prose(speaker, text)) }
                }
            case "image":
                let source = block["source"]
                if type == "user", source["type"].text == "base64", let data = source["data"].text,
                    let media = source["media_type"].text, Picture.allowedTypes.contains(media),
                    data.utf8.count <= 7 * 1024 * 1024, pictures.count < Picture.maximumCount
                {
                    pictures.append(Picture(name: "Image \(pictures.count + 1)", mediaType: media, data: data))
                } else {
                    parts.append("Image attachment")
                    toolParts.append(.prose(speaker, "Image attachment"))
                }
            case "tool_use":
                let name = block["name"].text ?? "Tool"
                tool = name
                let decision =
                    type == "assistant" && index == 0 && name == "ExitPlanMode"
                    ? row["planOutcome"].text.flatMap { ["approved", "rejected"].contains($0) ? $0 : nil } : nil
                toolParts.append(
                    .call(
                        id: type == "assistant" ? block["id"].text : nil, name: name,
                        input: block["input"], decision: decision))
                if type == "assistant", ["Write", "Edit", "MultiEdit", "NotebookEdit"].contains(name) {
                    editEvidence.append(block)
                }
                parts.append(block["input"].formatted)
            case "tool_result":
                tool = "Tool output"
                if type == "user", let id = block["tool_use_id"].text {
                    editEvidence.append(.object(["tool_use_id": .string(id), "is_error": block["is_error"]]))
                }
                let output = ToolOutput(block, location: .init(message: uuid, part: index), turn: turnID)
                toolParts.append(.result(id: type == "user" ? block["tool_use_id"].text : nil, output: output))
                failed = failed || output.failed
                parts.append(output.text)
            default: break
            }
        }
        guard !parts.isEmpty || !pictures.isEmpty || row["team"] != .null else { return nil }
        role = tool != nil ? .tool : speaker
        if tool == nil { toolParts = [] }
        heading = tool
        text = parts.joined(separator: "\n\n")
        if row["team"] != .null { team = row["team"] }
    }
}

struct Conversation: Sendable {
    let id: String
    var state = "offline"
    var model, mode, effort, title, folder, notice: String?
    var pending = [Pending]()
    var queue = [QueueItem]()
    var team: JSON?
    private(set) var stream = ""
    private(set) var streamRevision = 0
    private(set) var committedStreamID: Transcript.ID?
    var epoch: Int64?
    var seq: Int64 = 0
    var rows: [Message] = []
    var cursor: String?
    var warning: String?
    var loaded = false
    var refused: Set<String> = []
    private var started: Set<String> = []
    var live: Bool { epoch != nil && state != "exited" }
    var busy: Bool { ["running", "awaiting_input", "starting", "stopping"].contains(state) }

    enum Activity: Equatable, Sendable { case idle, working, needsInput }

    // The request and state arrive in separate frames. A paused turn can still queue and stop.
    var activity: Activity {
        if !pending.isEmpty || state == "awaiting_input" { return .needsInput }
        return busy ? .working : .idle
    }

    private var persisted = Set<String>()
    private var blocks: [Int: String] = [:]
    private var nonTextBlocks = Set<Int>()
    private var incomingMessageID: String?
    private var visibleMessageID: String?
    private var continuedText = ""

    private mutating func endSegment() {
        incomingMessageID = nil
        continuedText = ""
        blocks.removeAll(keepingCapacity: true)
        nonTextBlocks.removeAll(keepingCapacity: true)
    }

    private mutating func clearStream(committingTo id: Transcript.ID? = nil) {
        if !stream.isEmpty {
            committedStreamID = id
            streamRevision += 1
        }
        stream = ""
        visibleMessageID = nil
        endSegment()
    }

    init(id: String) { self.id = id }

    func settingsConflict(_ draft: Draft) -> String? {
        guard live else { return nil }
        if let mode, draft.options.permissionMode != mode {
            return "The running session changed permissions. Review Options before sending."
        }
        guard draft.team == nil else { return nil }
        if let requested = draft.options.model, model != requested {
            return "The running session changed models. Select the model again in Options."
        }
        if let requested = draft.options.effort, effort != requested {
            return "The running session changed reasoning effort. Review Options before sending."
        }
        return nil
    }

    func accepted(_ uuid: String, draft: Draft) -> Bool {
        if draft.acknowledgedAtStart && started.contains(uuid) { return true }
        return rows.contains { $0.role == .user && ($0.clientID == uuid || $0.id == uuid) }
    }

    func tailDistance(to cursor: String?) -> Int {
        guard let cursor, let first = rows.firstIndex(where: { $0.id == cursor }),
            let last = rows.lastIndex(where: { persisted.contains($0.id) })
        else { return 0 }
        return max(0, first - last)
    }

    mutating func merge(_ page: TranscriptPage, older: Bool) {
        // A read that started before a rating can finish after it. The Rust
        // report revision is monotonic even across overlapping history pages.
        var reviews = [String: TeamReview]()
        for row in rows { if let review = row.review { reviews[row.id] = review } }
        var incoming = page.records.compactMap(Message.init(record:))
        for index in incoming.indices {
            if let review = reviews[incoming[index].id] { incoming[index].retainReview(review) }
        }
        var seen = Set<String>()
        var keepCursor = false
        if older && page.cursorReset != true {
            rows = (incoming + rows).filter { seen.insert($0.id).inserted }
            persisted.formUnion(incoming.map(\.id))
        } else {
            let ids = Set(incoming.map(\.id))
            let olderRows: [Message]
            if page.cursorReset != true, page.hasMore, let first = incoming.first,
                persisted.contains(first.id), let overlap = rows.firstIndex(where: { $0.id == first.id })
            {
                olderRows = rows[..<overlap].filter { persisted.contains($0.id) }
                keepCursor = !olderRows.isEmpty
            } else {
                olderRows = []
            }
            let saved = (olderRows + incoming).filter { seen.insert($0.id).inserted }
            let replay = rows.filter { !persisted.contains($0.id) || seen.contains($0.id) }
            rows = live ? reconcile(saved: saved, replay: replay) : saved
            persisted = ids.union(olderRows.map(\.id))
            if epoch == nil {
                model = page.model
                effort = page.effort
            }
        }
        if !keepCursor { cursor = page.hasMore ? page.cursor : nil }
        warning = page.warning
        loaded = true
    }

    // A snapshot can start before the oldest loaded page. Only the tail after
    // the last shared ID is new. Keep active tool pairs between shared rows.
    private func reconcile(saved: [Message], replay: [Message]) -> [Message] {
        let ids = Set(saved.map(\.id))
        var before: [String: [Message]] = [:]
        var tail: [Message] = []
        var anchored = false
        for row in replay {
            if ids.contains(row.id) {
                if anchored && busy { before[row.id] = tail.filter { $0.role == .tool } }
                tail = []
                anchored = true
            } else {
                tail.append(row)
            }
        }
        return saved.flatMap { (before[$0.id] ?? []) + [$0] } + tail
    }

    mutating func snapshot(_ snapshot: Snapshot) {
        guard snapshot.sessionId == id else { return }
        if epoch == snapshot.startedAt, seq > snapshot.lastSeq { return }
        epoch = snapshot.startedAt
        seq = snapshot.lastSeq
        state = snapshot.state
        pending = snapshot.pending
        queue = snapshot.queue
        model = snapshot.model
        effort = snapshot.`init`?["effort"].text
        mode = snapshot.permissionMode
        title = snapshot.title
        folder = snapshot.cwd
        team = snapshot.team
        clearStream()
        let saved = rows.filter { persisted.contains($0.id) }
        rows = []
        for recent in snapshot.recent ?? [] where recent["type"].text == "cli" {
            let message = recent["message"]
            if ["user", "assistant", "command_lifecycle"].contains(message["type"].text) { applyCLI(message) }
        }
        rows = reconcile(saved: saved, replay: rows)
        for record in snapshot.inflight { applyCLI(record) }
        if state == "exited" { stopped() }
    }

    mutating func stopped() {
        state = "offline"
        pending = []
        queue = []
        if team?["finishedAt"].int == nil { team = nil }
        epoch = nil
        clearStream()
    }

    enum Outcome { case applied, ignored, resync, refresh }

    mutating func ingest(_ frame: Frame, generation: Int64) -> Outcome {
        guard frame.sessionId == id, frame.subscriptionId == generation else { return .ignored }
        if let snapshot = frame.snapshot, frame.type == "snapshot" {
            guard snapshot.sessionId == id else { return .ignored }
            self.snapshot(snapshot)
            return .refresh
        }
        if frame.type == "not_live" {
            stopped()
            return .refresh
        }
        guard frame.type == "event", let seq = frame.seq, let event = frame.event else { return .ignored }
        guard epoch != nil, frame.epoch == epoch else { return .resync }
        guard seq > self.seq else { return .ignored }
        guard seq == self.seq + 1 else { return .resync }
        self.seq = seq
        switch event.type {
        case "cli": if let message = event.message { applyCLI(message) }
        case "team": team = event.run
        case "state":
            state = event.state ?? state
            if state == "running", team?["finishedAt"].int != nil { team = nil }
            mode = event.permissionMode ?? mode
            model = event.model ?? model
            if state == "exited" {
                stopped()
                return .refresh
            }
            if state == "idle" {
                clearStream()
                return .refresh
            }
        case "queue": queue = event.queue ?? []
        case "notice": notice = event.message?.text
        case "input_requested":
            if let input = event.input, !pending.contains(where: { $0.id == input.id }) { pending.append(input) }
        case "input_resolved": pending.removeAll { $0.id == event.id }
        case "turn_result":
            clearStream()
            return .refresh
        case "exited":
            stopped()
            return .refresh
        default: break
        }
        return .applied
    }

    private mutating func applyCLI(_ message: JSON) {
        guard message["parent_tool_use_id"].text == nil else { return }
        if message["type"].text == "command_lifecycle" {
            guard let id = message["command_uuid"].text else { return }
            switch message["state"].text {
            case "cancelled":
                refused.insert(id)
                started.remove(id)
            case "started": started.insert(id)
            default: break
            }
        } else if message["type"].text == "stream_event" {
            let event = message["event"]
            switch event["type"].text {
            case "message_start":
                endSegment()
                incomingMessageID = event["message"]["id"].text
                // Antigravity resumes the same message after tools or thought segments.
                if let incomingMessageID, incomingMessageID == visibleMessageID { continuedText = stream }
                return
            case "message_stop":
                // Codex also sends this just before committing the visible text.
                endSegment()
                return
            case "content_block_start":
                guard let i = event["index"].int else { return }
                if event["content_block"]["type"].text == "text" {
                    nonTextBlocks.remove(i)
                    blocks[i] = event["content_block"]["text"].text ?? ""
                } else {
                    nonTextBlocks.insert(i)
                    blocks[i] = nil
                    return
                }
            case "content_block_delta":
                guard let i = event["index"].int, !nonTextBlocks.contains(i),
                    event["delta"]["type"].text.map({ $0 == "text_delta" }) ?? true,
                    let text = event["delta"]["text"].text
                else { return }
                blocks[i, default: ""] += text
            default: return
            }
            let segment = blocks.keys.sorted().compactMap { blocks[$0] }.joined(separator: "\n")
            guard !segment.isEmpty else { return }
            if !stream.isEmpty && incomingMessageID != visibleMessageID {
                committedStreamID = nil
                streamRevision += 1
            }
            visibleMessageID = incomingMessageID
            stream = continuedText + segment
        } else if message["type"].text == "system" && message["subtype"].text == "init" {
            model = message["model"].text ?? model
            effort = message["effort"].text
        } else if let row = Message(record: message) {
            // A tool record is never the replacement for a visible text segment.
            // Some providers assign a different ID when saving the same text.
            if message["type"].text == "assistant", !stream.isEmpty {
                let matchesID =
                    visibleMessageID == nil || visibleMessageID == row.id
                    || visibleMessageID == message["message"]["id"].text
                if row.role == .assistant, matchesID || row.text == stream {
                    clearStream(committingTo: .init(message: row.id, part: 0))
                } else if let index = row.toolParts.firstIndex(where: {
                    if case .prose(.assistant, let text) = $0 { return text == stream }
                    return false
                }) {
                    clearStream(committingTo: .init(message: row.id, part: index))
                }
            }
            if let index = rows.firstIndex(where: { $0.id == row.id }) {
                if !persisted.contains(row.id) { rows[index] = row }
            } else {
                rows.append(row)
            }
        }
    }
}
