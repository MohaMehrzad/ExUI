import XCTest

final class ExUIChecks: XCTestCase {
    private func decode<T: Decodable>(_ json: String, as type: T.Type = T.self) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    private func roster(gemini: Int = 25, claude: Int = 100) throws -> ModelRoster {
        let catalog: TeamCatalog = try decode(
            """
            {"google":{"installed":true,"models":[
                {"value":"gemini-4-neon-xhigh","displayName":"Neon"},
                {"value":"gemini-4-neon-medium","displayName":"Neon Medium"},
                {"value":"gemini-pro-orchestrator-test","displayName":"Orchestrator"},
                {"value":"claude-opus-5-5-high","displayName":"Opus"}],
                "limits":[{"name":"Weekly","remaining":\(gemini)}],
                "claudeLimits":[{"name":"5 hours","remaining":\(claude)}]},
                "astra":"gpt-6.3-astra","neon":"gemini-4-neon-xhigh","maxWorkers":6}
            """)
        let codex: ModelCatalog = try decode(
            """
            {"models":[
                {"value":"gpt-6.3-astra","displayName":"Astra","supportedEffortLevels":["low","xhigh","max"]},
                {"value":"gpt-5","displayName":"GPT","supportedEffortLevels":["low","high","high","bad value"]},
                {"value":"gpt-alias","displayName":"Alias","resolvedModel":"gpt-5"}]}
            """)
        return ModelRoster(teams: catalog, codex: codex)
    }

    func testTeamSelectionIsOptInAndKeepsAssignmentModesSeparate() throws {
        let roster = try roster()
        let draft = Draft()
        var selection = TeamSelection(draft: draft)
        XCTAssertNil(draft.team)
        let basic = selection.team(for: roster)
        XCTAssertNil(roster.issue(basic, manual: false))
        XCTAssertFalse(basic.shareMentions)
        XCTAssertNil(basic.shareChanges)
        XCTAssertEqual(basic.workspace?.model, roster.teams.neon)
        XCTAssertEqual(roster.models.count, 5)
        XCTAssertEqual(roster.levels("gpt-5"), ["low", "high"])
        XCTAssertEqual(roster.levels(roster.teams.astra), ["xhigh", "max"])
        selection.roles = ["R0001", "R1000"]
        selection.fallback = true
        selection.manual = true
        XCTAssertNotNil(roster.issue(selection.team(for: roster), manual: true))
        selection.toggle("gpt-5", limit: 6)
        selection.toggle(roster.teams.astra, limit: 6)
        selection.efforts = ["gpt-5": "high", roster.teams.astra: "xhigh"]
        selection.chooseLead("astra", roster: roster)
        let manual = selection.team(for: roster)
        XCTAssertNil(roster.issue(manual, manual: true))
        XCTAssertNil(manual.roleIds)
        XCTAssertNil(manual.fallback)
        XCTAssertEqual(manual.workers, ["gpt-5", roster.teams.neon])
        XCTAssertEqual(manual.efforts, ["gpt-5": "high"])
        XCTAssertEqual(manual.limit, 2)
        selection.manual = false
        let automatic = selection.team(for: roster)
        XCTAssertEqual(automatic.roleIds, ["R0001", "R1000"])
        XCTAssertTrue(automatic.workers.isEmpty)
        XCTAssertNil(automatic.efforts)
    }

    func testExhaustionFallbackAndTeamLimits() throws {
        let roster = try roster(gemini: 0)
        var selection = TeamSelection(draft: Draft())
        selection.fallback = true
        XCTAssertNotNil(roster.issue(selection.team(for: roster), manual: false))
        selection.executor = .init(model: roster.teams.astra)
        XCTAssertNotNil(roster.issue(selection.team(for: roster), manual: false))
        selection.executor?.effort = "xhigh"
        XCTAssertNil(roster.issue(selection.team(for: roster), manual: false))
        selection.calls = 7
        XCTAssertNotNil(roster.issue(selection.team(for: roster), manual: false))
        selection.calls = 8
        for roles in [["R0001", "R0001"], ["R1001"]] {
            selection.roles = roles
            XCTAssertNotNil(roster.issue(selection.team(for: roster), manual: false))
        }
        selection.manual = true
        selection.chooseLead("astra", roster: roster)
        selection.toggle(roster.teams.neon, limit: 6)
        XCTAssertNotNil(roster.issue(selection.team(for: roster), manual: true))
        XCTAssertEqual(SpecialistRole.directory.count, 1000)
        XCTAssertEqual(SpecialistRole.ids.count, 1000)
        XCTAssertEqual(SpecialistRole.directory.last?.subject, "Failure recovery")
    }

    func testDiscoveryFailureAndSpecialistEffortRules() throws {
        let known = try roster()
        let astra = known.teams.astra
        XCTAssertEqual(known.specialistLevels(astra), ["low", "xhigh", "max"])
        let team = Team(
            lead: "neon", limit: 1, workers: [astra], efforts: [astra: "low"],
            workspace: .init(model: "gpt-5"))
        XCTAssertNil(known.issue(team, manual: true))
        let google = TeamCatalog.Google(
            models: [], installed: true, error: "Unavailable", limits: [], claudeLimits: [])
        let catalog = TeamCatalog(google: google, astra: astra, neon: known.teams.neon, maxWorkers: 6)
        let partial = ModelRoster(teams: catalog, codex: ModelCatalog(models: known.models, configuredModel: nil))
        var choice = Team(lead: "astra", limit: 1, workspace: .init(model: "gpt-5"))
        XCTAssertNotNil(partial.issue(choice, manual: false))
        choice.lead = "neon"
        choice.fallback = true
        XCTAssertNil(partial.issue(choice, manual: false))
        XCTAssertNotNil(partial.issue(choice, manual: true))
    }

    func testTurningOffTeamRestoresTheLastSoloChoice() throws {
        let roster = try roster()
        let team = Team(
            lead: "neon", limit: 2, shareMentions: true, shareChanges: true,
            workspace: .init(model: "gpt-5"))
        for choice in [
            Team.direct(roster.teams.astra, effort: "max"), .direct(roster.teams.neon, effort: nil),
            .direct("claude-opus-5-5-high", effort: nil), nil,
        ] {
            var draft = Draft(team: choice)
            draft.select(team)
            draft.select(Team(lead: "astra", limit: 1))
            XCTAssertEqual(draft.previousDirect, choice)
            draft.select(draft.previousDirect)
            XCTAssertEqual(draft.team, choice)
            XCTAssertNil(draft.previousDirect)
        }
    }

    @MainActor func testImageImportsStayWithTheOriginalDraftAndRespectCapacity() async throws {
        let missing = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let store = WorkspaceStore(backend: Backend(launcher: Launcher(executable: missing)))
        let image = Picture(name: "one.png", mediaType: "image/png", data: "AA==")
        store.chooseFolder("/Atlas")
        let original = try XCTUnwrap(store.beginImport(count: 1))
        XCTAssertNil(store.beginImport(count: 1))
        store.chooseFolder("/Cart")
        let replacement = try XCTUnwrap(store.beginImport(count: 1))
        store.completeImport(original, result: .success([image]))
        XCTAssertTrue(store.importingImages)
        XCTAssertTrue(store.draft.images.isEmpty)
        store.navigate(.board)
        store.navigate(.home)
        store.completeImport(replacement, result: .success([image]))
        XCTAssertFalse(store.importingImages)
        XCTAssertTrue(store.draft.images.isEmpty)
        let current = try XCTUnwrap(store.beginImport(count: Picture.maximumCount))
        store.draft.images = [image]
        store.completeImport(current, result: .success(Array(repeating: image, count: Picture.maximumCount)))
        XCTAssertEqual(store.draft.images, [image])
        XCTAssertNotNil(store.error)
        XCTAssertNil(store.beginImport(count: Picture.maximumCount))
        await store.shutdown()
    }

    @MainActor func testFailedLauncherAndSwitchingProjectsProtectDraftAndSharing() async throws {
        let missing = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let store = WorkspaceStore(backend: Backend(launcher: Launcher(executable: missing)))
        store.chooseFolder("/Atlas")
        store.draft = Draft(
            text: "Keep this", team: Team(lead: "neon", limit: 3, shareMentions: true, shareChanges: true))
        store.start()
        for _ in 0..<100 where store.connection == .starting { try await Task.sleep(for: .milliseconds(20)) }
        guard case .failed = store.connection else {
            XCTFail("Missing helper did not fail")
            return
        }
        XCTAssertFalse(store.canSend)
        XCTAssertEqual(store.draft.text, "Keep this")
        store.chooseFolder("/Cart")
        XCTAssertEqual(store.draft.team?.shareMentions, false)
        XCTAssertNil(store.draft.team?.shareChanges)
        XCTAssertEqual(store.draft.text, "Keep this")
        await store.shutdown()
    }

    private func snapshot(id: String = "a", epoch: Int = 4, last: Int = 3, recent: String = "[]") throws
        -> Snapshot
    {
        try decode(
            """
            {"sessionId":"\(id)","state":"running","cwd":"/Atlas","model":"gpt-fixture","permissionMode":"plan",
            "init":{"effort":"high"},"startedAt":\(epoch),"lastSeq":\(last),"pending":[],"queue":[],"inflight":[],"recent":\(recent)}
            """)
    }

    private func event(seq: Int, epoch: Int = 4, generation: Int = 8, session: String = "a") throws -> Frame {
        try decode(
            """
            {"type":"event","sessionId":"\(session)","subscriptionId":\(generation),"epoch":\(epoch),"seq":\(seq),
             "event":{"type":"cli","message":{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"text":"word"}}}}}
            """)
    }

    func testMentionInsertionPreservesUnicodeAndQuotesFileNames() throws {
        let source = "Read 📚 @doc in project"
        let caret = try XCTUnwrap(source.firstRange(of: " in project")).lowerBound
        let mention = try XCTUnwrap(Mention(text: source, caret: caret, folder: "/Atlas"))
        XCTAssertEqual(mention.query, "doc")
        let path = "docs/📚 \"quotes\" and a space.md"
        let updated = try mention.inserting(.init(path: path, isDir: false))
        XCTAssertEqual(String(updated.text[updated.caret...]), " in project")
        let token = updated.text[..<updated.caret].dropFirst("Read 📚 @".count)
        XCTAssertEqual(try JSONDecoder().decode(String.self, from: Data(token.utf8)), path)
        for candidate in ["email@example", "@\"already quoted\"", "@doc@file", "hello", ""] {
            XCTAssertNil(Mention(text: candidate, caret: candidate.endIndex, folder: "/Atlas"))
        }
    }

    func testSettingsSearchFiltersByCapabilityAndMatchesAllTerms() {
        XCTAssertTrue(ControlPane.appearance.matches("Code width", mayConfigure: false))
        XCTAssertFalse(ControlPane.permissions.matches("trust", mayConfigure: false))
        XCTAssertTrue(ControlPane.permissions.matches("folder TRUST", mayConfigure: true))
        XCTAssertFalse(ControlPane.memory.matches("folder TRUST", mayConfigure: true))
        XCTAssertEqual(ControlPane.allCases.filter { $0.matches("", mayConfigure: false) }.count, 5)
    }

    func testLoginOnlyAcceptsExactLocalLauncherOutput() throws {
        let login = try Login("http://localhost:7101/login#t=Ab_09-\n")
        XCTAssertEqual(login.base.absoluteString, "http://127.0.0.1:7101")
        XCTAssertEqual(login.token, "Ab_09-")
        for url in [
            "http://localhost:0/login#t=a", "http://localhost:65536/login#t=b",
            "http://localhost:1234/login#t=", "https://localhost:7101/login#t=a",
            "http://localhost:7101@invalid/login#t=wrong", "http://localhost:7101/login?foo#t=a",
            "http://localhost:7101/login#t=wrong%0a", "http://localhost:7101/login#t=a\ninjected",
        ] {
            XCTAssertThrowsError(try Login(url))
        }
    }

    func testWrongSessionOutOfOrderAndDuplicateFrames() throws {
        var conversation = Conversation(id: "a")
        conversation.snapshot(try snapshot())
        XCTAssertEqual(conversation.ingest(try event(seq: 4, generation: 7), generation: 8), .ignored)
        XCTAssertEqual(conversation.ingest(try event(seq: 4, session: "b"), generation: 8), .ignored)
        XCTAssertEqual(conversation.ingest(try event(seq: 5), generation: 8), .resync)
        XCTAssertEqual(conversation.ingest(try event(seq: 4, epoch: 5), generation: 8), .resync)
        XCTAssertEqual(conversation.stream, "")
        XCTAssertEqual(conversation.ingest(try event(seq: 4), generation: 8), .applied)
        XCTAssertEqual(conversation.ingest(try event(seq: 4), generation: 8), .ignored)
        conversation.snapshot(try snapshot(last: 2))
        XCTAssertEqual(conversation.stream, "word")
        conversation.snapshot(try snapshot(epoch: 5, last: 0))
        XCTAssertEqual(conversation.stream, "")
        XCTAssertEqual(conversation.ingest(try event(seq: 1, epoch: 5), generation: 8), .applied)
    }

    func testActivityPausesForEitherRequestFrameWithoutDisablingQueue() throws {
        var chat = Conversation(id: "a")
        XCTAssertEqual(chat.activity, .idle)
        chat.snapshot(try snapshot())
        XCTAssertEqual(chat.activity, .working)
        func apply(_ seq: Int, _ event: String) throws {
            let frame: Frame = try decode(
                """
                {"type":"event","sessionId":"a","subscriptionId":8,"epoch":4,"seq":\(seq),"event":\(event)}
                """)
            XCTAssertEqual(chat.ingest(frame, generation: 8), .applied)
            XCTAssertTrue(chat.busy)
        }
        let request = #"{"id":"q","kind":"question","toolName":"AskUserQuestion","input":{}}"#
        try apply(4, #"{"type":"input_requested","input":\#(request)}"#)
        XCTAssertEqual(chat.activity, .needsInput)
        try apply(5, #"{"type":"state","state":"awaiting_input"}"#)
        try apply(6, #"{"type":"input_resolved","id":"q"}"#)
        XCTAssertTrue(chat.pending.isEmpty)
        XCTAssertEqual(chat.activity, .needsInput)
        try apply(7, #"{"type":"state","state":"running"}"#)
        XCTAssertEqual(chat.activity, .working)
        chat.stopped()
        XCTAssertEqual(chat.activity, .idle)
    }

    func testStreamKeepsTheLastTextUntilCommitAndSkipsNonTextBlocks() throws {
        var chat = Conversation(id: "a")
        chat.snapshot(try snapshot())
        func frame(_ seq: Int, _ event: String) throws -> Frame {
            try decode(
                """
                {"type":"event","sessionId":"a","subscriptionId":8,"epoch":4,"seq":\(seq),
                 "event":{"type":"cli","message":{"type":"stream_event","event":\(event)}}}
                """)
        }
        let thinking = #"{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}"#
        XCTAssertEqual(chat.ingest(try frame(4, thinking), generation: 8), .applied)
        XCTAssertEqual(chat.ingest(try event(seq: 5), generation: 8), .applied)
        XCTAssertEqual(chat.stream, "")
        _ = chat.ingest(try frame(6, #"{"type":"message_start"}"#), generation: 8)
        _ = chat.ingest(try event(seq: 7), generation: 8)
        _ = chat.ingest(try frame(8, #"{"type":"message_stop"}"#), generation: 8)
        XCTAssertEqual(chat.stream, "word")
        let committed: Frame = try decode(
            """
            {"type":"event","sessionId":"a","subscriptionId":8,"epoch":4,"seq":9,"event":{"type":"cli",
              "message":{"type":"assistant","uuid":"message","message":{"content":"word"}}}}
            """)
        _ = chat.ingest(committed, generation: 8)
        XCTAssertEqual(chat.stream, "")
        XCTAssertEqual(chat.rows.map(\.text), ["word"])
        XCTAssertEqual(chat.committedStreamID, .init(message: "message", part: 0))
    }

    func testInterruptedSegmentsResumeOnlyTheSameVisibleMessage() throws {
        var chat = Conversation(id: "a")
        chat.snapshot(try snapshot())
        var seq = 3
        func emit(_ record: String, streaming: Bool = true) throws {
            seq += 1
            let message = streaming ? #"{"type":"stream_event","event":\#(record)}"# : record
            let frame: Frame = try decode(
                """
                {"type":"event","sessionId":"a","subscriptionId":8,"epoch":4,"seq":\(seq),
                 "event":{"type":"cli","message":\(message)}}
                """)
            XCTAssertEqual(chat.ingest(frame, generation: 8), .applied)
        }
        func segment(_ id: String, _ text: String, kind: String = "text") throws {
            try emit(#"{"type":"message_start","message":{"id":"\#(id)"}}"#)
            try emit(#"{"type":"content_block_start","index":0,"content_block":{"type":"\#(kind)"}}"#)
            try emit(#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"\#(text)"}}"#)
            try emit(#"{"type":"message_stop"}"#)
        }
        try segment("msg_exui_a_17", "First ")
        let revision = chat.streamRevision
        try emit(
            """
            {"type":"assistant","uuid":"tool-1","message":{"content":[
              {"type":"tool_use","name":"Read","id":"file","input":{"file_path":"Map.swift"}}]}}
            """, streaming: false)
        XCTAssertEqual(chat.stream, "First ")
        XCTAssertNil(chat.committedStreamID)
        try segment("msg_exui_a_17-thought", "invisible", kind: "thinking")
        XCTAssertEqual(chat.stream, "First ")
        try segment("msg_exui_a_17", "answer")
        XCTAssertEqual(chat.streamRevision, revision)
        XCTAssertEqual(chat.stream, "First answer")
        try emit(
            """
            {"type":"assistant","uuid":"msg_exui_a_17","message":{"content":[
              {"type":"thinking","thinking":"invisible"},{"type":"text","text":"First answer"}]}}
            """, streaming: false)
        XCTAssertTrue(chat.stream.isEmpty)
        XCTAssertEqual(chat.committedStreamID, .init(message: "msg_exui_a_17", part: 0))
        XCTAssertEqual(chat.streamRevision, revision + 1)
        try segment("new-message", "Second")
        try segment("unrelated", "Third")
        XCTAssertEqual(chat.stream, "Third")
        XCTAssertNil(chat.committedStreamID)
        try emit(
            """
            {"type":"assistant","uuid":"mixed","message":{"content":[
              {"type":"tool_use","name":"Read","id":"file2","input":{}},{"type":"text","text":"Third"}]}}
            """, streaming: false)
        XCTAssertTrue(chat.stream.isEmpty)
        XCTAssertEqual(chat.committedStreamID, .init(message: "mixed", part: 1))
    }

    func testInterleavedPlanUpdateNeitherDropsTextNorRevealsOtherBlocks() throws {
        for kind in ["text", "thinking", "tool_use"] {
            var chat = Conversation(id: "a")
            chat.snapshot(try snapshot())
            let start: Frame = try decode(
                """
                {"type":"event","sessionId":"a","subscriptionId":8,"epoch":4,"seq":4,
                 "event":{"type":"cli","message":{"type":"stream_event","event":{"type":"content_block_start",
                   "index":0,"content_block":{"type":"\(kind)"}}}}}
                """)
            let update: Frame = try decode(
                """
                {"type":"event","sessionId":"a","subscriptionId":8,"epoch":4,"seq":6,
                 "event":{"type":"cli","message":{"type":"assistant","uuid":"plan","message":{"content":[
                  {"type":"tool_use","id":"tasks","name":"TodoWrite","input":{"todos":[]}}]}}}}
                """)
            for frame in [start, try event(seq: 5), update, try event(seq: 7)] {
                XCTAssertEqual(chat.ingest(frame, generation: 8), .applied)
            }
            XCTAssertEqual(chat.stream, kind == "text" ? "wordword" : "")
            XCTAssertEqual(chat.rows.first?.heading, "TodoWrite")
        }
    }

    func testRepeatedMessageTextIsNotIdentity() throws {
        let rows = """
            [{"type":"user","uuid":"1","message":{"content":"same"}},
            {"type":"user","uuid":"2","message":{"content":"same"}},
            {"type":"user","uuid":"2","message":{"content":"same"}},
            {"type":"assistant","parent_tool_use_id":"sub","uuid":"3","message":{"content":"private step"}}]
            """
        let page: TranscriptPage = try decode(#"{"hasMore":false,"records":\#(rows)}"#)
        var chat = Conversation(id: "a")
        chat.merge(page, older: false)
        chat.merge(page, older: false)
        XCTAssertEqual(chat.rows.map(\.id), ["1", "2"])
    }

    func testReplayAndOlderPagesInBothArrivalOrders() throws {
        let records = (1...151).map { #"{"type":"user","uuid":"u\#($0)","message":{"content":"hello"}}"# }
        let recent = "[" + records.map { #"{"type":"cli","message":\#($0)}"# }.joined(separator: ",") + "]"
        let saved: TranscriptPage = try decode(
            #"{"hasMore":true,"cursor":"2","records":[\#(records.dropFirst().joined(separator: ","))]}"#)
        let older: TranscriptPage = try decode(#"{"hasMore":false,"records":[\#(records[0])]}"#)
        for first in [true, false] {
            var chat = Conversation(id: "a")
            if first { chat.snapshot(try snapshot(recent: recent)) }
            chat.merge(saved, older: false)
            if !first { chat.snapshot(try snapshot(recent: recent)) }
            XCTAssertEqual(chat.rows.map(\.id), (2...151).map { "u\($0)" })
            XCTAssertEqual(chat.effort, "high")
            chat.merge(older, older: true)
            chat.merge(saved, older: false)
            XCTAssertEqual(chat.rows.map(\.id), (1...151).map { "u\($0)" })
            XCTAssertNil(chat.cursor)
            chat.stopped()
            chat.merge(try decode(#"{"hasMore":false,"records":[],"cursorReset":true}"#), older: true)
            XCTAssertTrue(chat.rows.isEmpty)
        }
    }

    func testRefusalSurvivesResubscription() throws {
        let command =
            #"{"type":"cli","message":{"type":"command_lifecycle","state":"cancelled","command_uuid":"abcd"}}"#
        var chat = Conversation(id: "a")
        chat.snapshot(try snapshot(recent: "[\(command)]"))
        XCTAssertTrue(chat.refused.contains("abcd"))
        XCTAssertTrue(chat.rows.isEmpty)
    }

    func testNativeCommandsReceiveLifecycleAcknowledgementsWithoutUserEchoes() throws {
        let start = #"{"type":"cli","message":{"type":"command_lifecycle","state":"started","command_uuid":"u"}}"#
        var chat = Conversation(id: "a")
        chat.snapshot(try snapshot(recent: "[\(start)]"))
        for text in [" /review", "/review the workspace", "/compact\n"] {
            let draft = Draft(text: text)
            XCTAssertTrue(draft.nativeCommand)
            XCTAssertTrue(chat.accepted("u", draft: draft))
            XCTAssertFalse(chat.accepted("v", draft: draft))
        }
        XCTAssertTrue(Draft(text: "/compact notes").nativeCommand)
        XCTAssertFalse(chat.accepted("u", draft: Draft(text: "/compact notes")))
        XCTAssertFalse(Draft(text: "/reviewing").nativeCommand)
        let picture = Picture(name: "a", mediaType: "image/png", data: "Ag==")
        XCTAssertFalse(chat.accepted("u", draft: Draft(text: "/compact", images: [picture])))
        chat.snapshot(
            try snapshot(
                recent:
                    #"[{"type":"cli","message":{"uuid":"m","type":"user","clientUuid":"u","message":{"content":"ok"}}}]"#
            ))
        XCTAssertTrue(chat.accepted("u", draft: Draft(text: "ok")))
        XCTAssertTrue(chat.accepted("m", draft: Draft(text: "ok")))
    }

    func testExitedSnapshotReleasesEpoch() throws {
        var chat = Conversation(id: "a")
        let closed: Snapshot = try decode(
            """
            {"sessionId":"a","state":"exited","cwd":"/Atlas","startedAt":16,"lastSeq":9,"pending":[],"queue":[],"inflight":[]}
            """)
        chat.snapshot(closed)
        XCTAssertNil(chat.epoch)
        XCTAssertFalse(chat.live)
        chat.snapshot(try snapshot(epoch: 17, last: 0))
        XCTAssertTrue(chat.live)
        XCTAssertEqual(chat.epoch, 17)
    }

    func testSettingsDriftAndIndependentDraftContent() throws {
        var chat = Conversation(id: "a")
        chat.snapshot(try snapshot())
        let draft = Draft(
            text: "testing", options: Launch(permissionMode: "plan", model: "gpt-fixture", effort: "high"))
        XCTAssertNil(chat.settingsConflict(draft))
        var changed = draft
        changed.options.effort = "low"
        XCTAssertNotNil(chat.settingsConflict(changed))
        changed.clearSubmittedContent(matching: draft)
        XCTAssertEqual(changed.text, "")
        XCTAssertEqual(changed.options.effort, "low")
        changed.text = "writing the next message"
        changed.clearSubmittedContent(matching: draft)
        XCTAssertTrue(changed.hasContent)
        changed.options.permissionMode = "default"
        XCTAssertTrue(chat.settingsConflict(changed)?.contains("permissions") == true)
    }

    func testLongTurnBridgesGapBetweenLoadedPagesAndLatestTail() throws {
        let records = (1...451).map { #"{"type":"user","uuid":"u\#($0)","message":{"content":"line"}}"# }
        func page(_ range: ClosedRange<Int>) throws -> TranscriptPage {
            let selected = records[(range.lowerBound - 1)...(range.upperBound - 1)].joined(separator: ",")
            return try decode(
                #"{"hasMore":\#(range.lowerBound > 1),"cursor":"u\#(range.lowerBound)","records":[\#(selected)]}"#)
        }
        var chat = Conversation(id: "a")
        chat.merge(try page(1...300), older: false)
        let tail =
            "[" + records.dropFirst(299).map { #"{"type":"cli","message":\#($0)}"# }.joined(separator: ",") + "]"
        chat.snapshot(try snapshot(recent: tail))
        let newest = try page(302...451)
        XCTAssertEqual(chat.tailDistance(to: newest.cursor), 2)
        chat.merge(newest.prepending(try page(152...301)), older: false)
        XCTAssertEqual(chat.rows.map(\.id), (1...451).map { "u\($0)" })
        XCTAssertNil(chat.cursor)
        XCTAssertEqual(chat.tailDistance(to: newest.cursor), 0)
    }

    func testFullAccessRequiresALocalAccountWithSessionMode() {
        func account(remote: Bool, can: [String]) -> Identity {
            Identity(can: can, version: "0.5.6", remote: remote, buildId: "test")
        }
        XCTAssertTrue(account(remote: false, can: ["read", "session_mode"]).canAllowFullAccess)
        XCTAssertFalse(account(remote: true, can: ["read", "session_mode"]).canAllowFullAccess)
        XCTAssertFalse(account(remote: false, can: ["read", "chat"]).canAllowFullAccess)
    }

    func testFullAccessRequiresConfirmationForTheExactLaunch() throws {
        var draft = Draft(text: "test", options: Launch(permissionMode: Launch.fullAccess))
        func request(session: String?, folder: String = "/Atlas", live: Bool = false) -> Submission {
            Submission(session: session, cwd: folder, draft: draft, priority: "next", wasLive: live)
        }
        XCTAssertThrowsError(try request(session: nil).launchOptions())
        XCTAssertThrowsError(try request(session: "chat").launchOptions())
        XCTAssertEqual(try request(session: "chat", live: true).launchOptions().permissionMode, "dontAsk")
        draft.fullAccessLaunch = .init(session: nil, folder: "/Atlas", ways: 1, previousMode: "default")
        let launch = try request(session: nil).launchOptions()
        XCTAssertEqual(launch.permissionMode, "bypassPermissions")
        let wire: JSON = try JSONDecoder().decode(JSON.self, from: JSONEncoder().encode(launch))
        XCTAssertEqual(Set(wire.fields.keys), ["permissionMode", "addDirs"])
        XCTAssertThrowsError(try request(session: nil, folder: "/Cart").launchOptions())
        XCTAssertThrowsError(try request(session: "chat").launchOptions())
        draft.fullAccessLaunch = .init(session: "chat", folder: "/Atlas", ways: 1, previousMode: "dontAsk")
        XCTAssertEqual(try request(session: "chat").launchOptions().permissionMode, "bypassPermissions")
        XCTAssertThrowsError(try request(session: "other").launchOptions())
        XCTAssertThrowsError(try request(session: nil).launchOptions())
        XCTAssertEqual(try request(session: "chat", live: true).launchOptions().permissionMode, "dontAsk")
        draft.resetFullAccess()
        XCTAssertEqual(draft.options.permissionMode, "dontAsk")
        XCTAssertEqual(draft.text, "test")
    }

    func testComparisonFullAccessIsBoundToTheConfirmedCount() throws {
        var draft = Draft(text: "test", options: Launch(permissionMode: Launch.fullAccess), ways: 2)
        func request() throws -> ComparisonRequest {
            try ComparisonRequest(Submission(session: nil, cwd: "/Atlas", draft: draft, priority: "next"))
        }
        XCTAssertThrowsError(try request())
        draft.fullAccessLaunch = .init(session: nil, folder: "/Atlas", ways: 1, previousMode: "plan")
        XCTAssertThrowsError(try request())
        draft.fullAccessLaunch = .init(session: nil, folder: "/Atlas", ways: 2, previousMode: "plan")
        XCTAssertEqual(try request().options.permissionMode, "bypassPermissions")
        draft.ways = 4
        draft.ways = 2
        XCTAssertNil(draft.fullAccessLaunch)
        XCTAssertEqual(try request().options.permissionMode, "plan")
    }

    @MainActor func testFullAccessDoesNotFollowDraftAcrossProjectsOrNavigation() {
        let store = WorkspaceStore(backend: Backend(launcher: Launcher(executable: URL(filePath: "/unused"))))
        store.draft = Draft(text: "Keep this draft", options: Launch(permissionMode: Launch.fullAccess))
        store.draft.fullAccessLaunch = .init(session: nil, folder: nil, ways: 1, previousMode: "dontAsk")
        store.chooseFolder("/Atlas")
        XCTAssertTrue(store.hasPendingFullAccess)
        store.chooseFolder("/Cart")
        store.chooseFolder("/Atlas")
        XCTAssertFalse(store.hasPendingFullAccess)
        XCTAssertEqual(store.draft.options.permissionMode, "dontAsk")
        store.draft.options.permissionMode = Launch.fullAccess
        store.draft.fullAccessLaunch = .init(session: nil, folder: "/Atlas", ways: 1, previousMode: "plan")
        store.navigate(.board)
        store.navigate(.home)
        XCTAssertEqual(store.draft.text, "Keep this draft")
        XCTAssertEqual(store.draft.options.permissionMode, "plan")
        XCTAssertFalse(store.hasPendingFullAccess)
    }

    func testComparisonRequiresIsolatedTextOnlyCodexSessions() throws {
        func request(_ draft: Draft, session: String? = nil) throws -> ComparisonRequest {
            try ComparisonRequest(Submission(session: session, cwd: "/Cart", draft: draft, priority: "next"))
        }
        var draft = Draft(text: "write a test", ways: 2)
        XCTAssertEqual(try request(draft).options.permissionMode, "acceptEdits")
        XCTAssertFalse(try request(draft).trustFolder)
        XCTAssertThrowsError(try request(draft, session: "running"))
        draft.options.permissionMode = "dontAsk"
        draft.ways = 4
        XCTAssertEqual(try request(draft).options.permissionMode, "dontAsk")
        draft.ways = 5
        XCTAssertThrowsError(try request(draft))
        draft.ways = 3
        draft.team = Team.direct("gemini-fixture", effort: nil)
        XCTAssertThrowsError(try request(draft))
        draft.team = nil
        draft.images = [Picture(name: "a", mediaType: "image/png", data: "Ag==")]
        XCTAssertThrowsError(try request(draft))
        XCTAssertThrowsError(try request(Draft(text: "   ", ways: 2)))
    }

    func testServerCompatibilityRequiresSubscriptionIDs() {
        func supports(_ version: String) -> Bool {
            Identity(can: ["read"], version: version, remote: false, buildId: "test").supportsSubscriptions
        }
        XCTAssertTrue(supports("0.5.6"))
        XCTAssertTrue(supports("0.5.10"))
        for version in ["", "0.5", "0.5.0", "0.5.1", "0.6.0", "0.5.6-unknown", "0.5.6.0"] {
            XCTAssertFalse(supports(version))
        }
    }

    func testQuestionFieldsKeepProviderIDsAndTypedAnswers() throws {
        let input: Pending = try decode(
            """
            {"id":"q","kind":"question","toolName":"AskUserQuestion","input":{"questions":[
            {"id":"a","question":"Choose","isOther":false,"options":[{"label":"Red","value":"r"},{"label":"Blue","value":"b"}]},
            {"id":"b","question":"Choose","required":false,"isOther":false,"fieldType":"array","minItems":2,
             "options":[{"label":"Red","value":"r"},{"label":"Blue","value":"b"}]},
            {"id":"c","question":"Count","fieldType":"integer","minimum":1,"maximum":9007199254740993},
            {"id":"z","question":"Empty set","fieldType":"array","minItems":0,"maxItems":0,"options":[{"label":"X"}]}
            ]}}
            """)
        let fields = try XCTUnwrap(input.questions)
        XCTAssertEqual(fields.map(\.key), ["a", "b", "c", "z"])
        let choices = try XCTUnwrap(fields[0].options)
        var answer = Question.Answer()
        XCTAssertNotNil(fields[0].issue(answer))
        XCTAssertFalse(fields[0].acceptsText)
        XCTAssertNil(fields[1].value(answer))
        XCTAssertEqual(fields[3].value(answer), .array([]))
        answer.choose(choices[0], for: fields[0])
        XCTAssertEqual(fields[0].value(answer), .string("r"))
        XCTAssertNotNil(fields[1].issue(answer))
        answer.choose(choices[1], for: fields[1])
        XCTAssertNil(fields[1].issue(answer))
        XCTAssertEqual(fields[1].value(answer), .array([.string("r"), .string("b")]))
        answer.type("9007199254740993", for: fields[2])
        XCTAssertEqual(fields[2].value(answer), .string("9007199254740993"))
        XCTAssertNil(fields[2].issue(answer))
        for invalid in ["0", "1.4", "1E3", "9007199254740994", "00002", "NaN"] {
            answer.type(invalid, for: fields[2])
            XCTAssertNotNil(fields[2].issue(answer))
        }
    }

    func testQuestionValidationAndUnsupportedShapes() throws {
        let date: Question = try decode(#"{"question":"Date","fieldType":"string","format":"date"}"#)
        XCTAssertNotNil(date.issue(.init(other: "2026-02-29")))
        XCTAssertNil(date.issue(.init(other: "2028-02-29")))
        let text: Question = try decode(#"{"question":"Text","fieldType":"string","maxLength":3}"#)
        XCTAssertNil(text.issue(.init(other: "💡💡💡")))
        XCTAssertNotNil(text.issue(.init(other: "💡💡💡💡")))
        let secret: Question = try decode(#"{"question":"Value","isSecret":true}"#)
        XCTAssertEqual(secret.value(.init(other: " exact ")), .string(" exact "))
        let invalid: Pending = try decode(
            """
            {"id":"q","kind":"question","toolName":"AskUserQuestion","input":{"questions":[
            {"question":"Same label"},{"question":"Same label"}]}}
            """)
        XCTAssertNil(invalid.questions)
    }

    func testComparisonCleanupCannotReuseOlderConfirmation() {
        func group(kept: Int?) -> AttemptGroup {
            AttemptGroup(
                id: "g", repo: "/repo", prompt: "write", base: "abc", status: "open",
                createdAt: 0, kept: kept, attempts: [])
        }
        let original = group(kept: nil)
        let pending = group(kept: 0)
        let applied = group(kept: 1)
        XCTAssertFalse(pending.canChoose)
        XCTAssertFalse(applied.stillMatches(original, for: .discard))
        XCTAssertFalse(pending.stillMatches(original, for: .discard))
        XCTAssertFalse(pending.stillMatches(pending, for: .cleanup(number: 0)))
        XCTAssertFalse(applied.stillMatches(applied, for: .cleanup(number: 2)))
        XCTAssertTrue(applied.stillMatches(applied, for: .cleanup(number: 1)))
    }

    func testUsageRejectsExpiredMissingAndStaleEstimates() throws {
        let now = Date(timeIntervalSince1970: 20_000)
        let reply: Usage = try decode(
            """
            {"observedAt":20000000,"rate_limits_available":true,"rate_limits":{
            "primary":{"utilization":50,"windowDurationMins":300,"resets_at":32000},
            "secondary":{"utilization":38,"windowDurationMins":10080,"resets_at":19000}}}
            """)
        let windows = reply.readings(now: now)
        XCTAssertEqual(windows.count, 1)
        XCTAssertEqual(windows.first?.label, "5h")
        XCTAssertEqual(windows.first?.estimatedLimit, Date(timeIntervalSince1970: 26_000))
        XCTAssertNil(reply.readings(now: now.addingTimeInterval(91)).first?.estimatedLimit)
        XCTAssertTrue(reply.readings(now: now.addingTimeInterval(12_001)).isEmpty)
        let missing: Usage = try decode("{}")
        XCTAssertTrue(missing.readings(now: now).isEmpty)
    }

    func testBoardAndSidebarPartition() throws {
        let rows: [Session] = try decode(
            """
            [{"sessionId":"1","title":"A","cwd":"/first/chat","updatedAt":"2026-01-01T10:00:00Z","pinned":false,"archived":false,"external":false},
             {"sessionId":"2","title":"B","cwd":"/second/chat","updatedAt":"2026-01-01T11:00:00.300Z","pinned":false,"archived":false,"external":false},
             {"sessionId":"3","title":"C","cwd":"/x","pinned":true,"archived":false,"external":true},
             {"sessionId":"4","title":"D","cwd":"/x","pinned":false,"archived":false,"external":false,"live":{"sessionId":"4","cwd":"/x","state":"awaiting_input","kind":"chat"}}]
            """)
        let groups = SessionGroup.grouped(rows, in: [])
        XCTAssertEqual(groups.map(\.name), ["second/chat", "first/chat"])
        let now = try XCTUnwrap(rows[1].updated)
        XCTAssertEqual(BoardLane.recent.sessions(rows, now: now).map(\.id), ["1", "2"])
        XCTAssertEqual(BoardLane.terminal.sessions(rows, now: now).map(\.id), ["3"])
        XCTAssertEqual(BoardLane.needs.sessions(rows, now: now).map(\.id), ["4"])
        XCTAssertTrue(BoardLane.working.sessions(rows, now: now).isEmpty)
    }
}
