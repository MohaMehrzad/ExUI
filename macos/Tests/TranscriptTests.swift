import XCTest

final class TranscriptTests: XCTestCase {
    private func row(
        _ id: String, _ blocks: [JSON], role: String = "assistant", turn: String? = nil
    ) throws -> Message {
        try XCTUnwrap(
            Message(
                record: .object([
                    "uuid": .string(id), "type": .string(role), "turnId": turn.map(JSON.string) ?? .null,
                    "message": .object(["content": .array(blocks)]),
                ])))
    }

    private func text(_ value: String) -> JSON {
        .object(["type": .string("text"), "text": .string(value)])
    }

    private func call(_ id: String, name: String = "Bash") -> JSON {
        .object([
            "type": .string("tool_use"), "name": .string(name), "id": .string(id),
            "input": .object(["command": .string("echo \(id)")]),
        ])
    }

    private func result(_ id: String, failed: Bool = false) -> JSON {
        .object([
            "type": .string("tool_result"), "tool_use_id": .string(id), "content": .array([text(id)]),
            "is_error": .bool(failed),
        ])
    }

    func testParallelResultsStayWithTheirCallsAcrossProgressMessages() throws {
        let calls = try row("actions", [text("Starting"), call("a"), call("b", name: "WebSearch")])
        let progress = try row("middle", [text("Still checking")])
        let results = try row("results", [result("b", failed: true), result("a")], role: "user")
        let saved = Transcript([calls, progress, results]).entries
        XCTAssertEqual(saved.map(\.steps.count), [0, 2, 0])
        XCTAssertEqual(saved.compactMap(\.message?.text), ["Starting", "Still checking"])
        XCTAssertEqual(saved[1].steps.map(\.kind), [.command, .search])
        XCTAssertEqual(saved[1].steps.map(\.output?.text), ["a", "b"])
        XCTAssertEqual(saved[1].steps.map(\.output?.failed), [false, true])
        XCTAssertEqual(saved[1].id, Transcript([calls]).entries.last?.id)
        XCTAssertTrue(results.failed)
        XCTAssertEqual(results.heading, "Tool output")
        XCTAssertEqual(results.editEvidence.count, 2)
        XCTAssertEqual(Set(saved.map(\.id)).count, saved.count)
    }

    func testNeverPairDifferentTurnsOrSeparatePrompts() throws {
        let first = try row("one", [call("a")], turn: "1")
        let unmatched = try row("two", [result("a")], role: "user", turn: "2")
        let next = try row("three", [call("a")])
        let prompt = try row("four", [text("Next question")], role: "user")
        let later = try row("five", [result("a")], role: "user")
        let lines = Transcript([first, unmatched, next, prompt, later]).entries
        XCTAssertEqual(lines.map(\.steps.count), [1, 2, 0, 1])
        XCTAssertEqual(lines.flatMap(\.steps).map(\.output?.text), [nil, "a", nil, "a"])
        XCTAssertEqual(lines.flatMap(\.steps).map(\.kind), [.command, .result, .command, .result])
    }

    func testUnmatchedRepeatedAndEmptyIdentifiersRemainInspectable() throws {
        let calls = try row("calls", [call(""), call("dup"), call("dup")])
        let results = try row("results", [result(""), result("dup"), result("dup")], role: "user")
        let lines = Transcript([calls, results]).entries
        XCTAssertEqual(lines.count, 1)
        XCTAssertEqual(lines[0].steps.map(\.output?.text), [nil, nil, nil, "", "dup", "dup"])
        XCTAssertEqual(Set(lines[0].steps.map(\.id)).count, 6)
    }

    func testExitCodeAndStructuredContentRemainVisible() throws {
        let output = ToolOutput(
            .object([
                "exitCode": .integer(9), "is_error": .bool(false),
                "content": .array([text("Error"), .object(["path": .string("Map.swift")])]),
            ]))
        XCTAssertTrue(output.failed)
        XCTAssertEqual(output.exitCode, 9)
        XCTAssertTrue(output.text.contains("Map.swift"))
        XCTAssertTrue(ToolOutput(.object(["status": .string("cancelled")])).failed)
        XCTAssertEqual(
            ToolOutput(.object(["exitCode": .integer(0), "is_error": .bool(true)])).outcome,
            "Failed · Exit 0")
        XCTAssertEqual(ToolOutput(.object(["exit_code": .integer(0)])).outcome, "Exit 0")
        XCTAssertEqual(ToolOutput(.object(["status": .string("denied")])).outcome, "Denied")
    }

    func testFullOutputIDIsASingleRecordComponent() throws {
        func component(_ id: String) throws -> String {
            try ToolOutput.Reference(location: .init(message: id, part: 0), key: nil, turn: nil).recordComponent()
        }
        let agyID = "agy-tool:turn-7:rpc.42-result"
        XCTAssertEqual(try component(agyID), agyID)
        for invalid in [
            "", ".", "..", "../id", "p/q", "q\\p", "a%2fb", "a?b", "#id", "\n", String(repeating: "x", count: 513),
        ] {
            XCTAssertThrowsError(try component(invalid))
        }
    }

    func testActivityAbutsButNeverSwallowsCommentary() throws {
        let first = try row(
            "one", [call("r", name: "mcp__workspace_memory__recall"), text("Progress"), call("c")])
        let next = try row("two", [result("r"), result("c"), text("Please explain")], role: "user")
        let lines = Transcript([first, next]).entries
        XCTAssertEqual(lines.map(\.steps.count), [1, 0, 1, 0])
        XCTAssertEqual(lines.compactMap(\.message?.role), [.assistant, .user])
        XCTAssertEqual(lines.compactMap(\.message?.text), ["Progress", "Please explain"])
        XCTAssertEqual(lines[0].steps.first?.title, "Workspace Memory · Recall")
        XCTAssertEqual(lines[2].steps.first?.command, "echo c")
        XCTAssertEqual(lines[2].steps.first?.output?.text, "c")
    }

    func testFileChangesRetainVerbatimBeforeAndAfterIncludingDeletions() throws {
        let input: JSON = .object([
            "file_path": .string("Map/Cache.Swift"),
            "edits": .array([
                .object(["old_string": .string("a\n  b"), "new_string": .string("a\n  🌱")]),
                .object(["old_string": .string("gone\n"), "new_string": .string("")]),
            ]),
        ])
        let step = ToolStep(id: .init(message: "file", part: 7), name: "MultiEdit", input: input)
        guard case .edits(let path, let items) = step.presentation else { return XCTFail("Missing file edits") }
        XCTAssertEqual(CodeSyntax.language(forFile: path), "swift")
        XCTAssertEqual(items.map(\.before), ["a\n  b", "gone\n"])
        XCTAssertEqual(items.map(\.after), ["a\n  🌱", ""])
        XCTAssertEqual(step.input, input)
        XCTAssertEqual(CodeSyntax.language(forFile: "/a/notes.confidential"), "text")
        let invalid = ToolStep(id: step.id, name: "Edit", input: input)
        guard case .raw = invalid.presentation else { return XCTFail("Incomplete input must remain available") }
    }

    func testManyPairsBecomeOneDisclosureWithStableIdentity() throws {
        var rows = [Message]()
        for i in 0..<1_000 {
            rows.append(try row("call-\(i)", [call("\(i)")]))
            rows.append(try row("output-\(i)", [result("\(i)")], role: "user"))
        }
        let lines = Transcript(rows).entries
        XCTAssertEqual(lines.count, 1)
        XCTAssertEqual(lines.first?.steps.count, 1_000)
        XCTAssertEqual(lines.first?.steps.last?.output?.text, "999")
        XCTAssertEqual(lines.first?.id, Transcript(Array(rows.prefix(1))).entries.first?.id)
    }

    func testSteeringMessageSplitsTheGroupButKeepsTheActiveTurn() throws {
        let entries = try Transcript([
            row("a", [call("build")], turn: "turn"),
            row("steer", [text("Check warnings too")], role: "user", turn: "turn"),
            row("b", [result("build")], role: "user", turn: "turn"),
            row("c", [call("lint")], turn: "turn"),
        ]).entries
        XCTAssertEqual(entries.map(\.steps.count), [1, 0, 1])
        XCTAssertEqual(entries.first?.steps.first?.output?.text, "build")
        XCTAssertEqual(entries[1].message?.text, "Check warnings too")
    }

    func testTruncatedRecordRequiresTheMatchingSessionTurnBlockAndTool() throws {
        let start = try row("one", [call("build")])
        var shortened = result("build").fields
        shortened["truncated"] = .bool(true)
        let end = try row("result-1", [.null, .object(shortened)], role: "user")
        let step = try XCTUnwrap(Transcript([start, end]).entries.first?.steps.first)
        let ref = try XCTUnwrap(step.output?.preview)
        XCTAssertEqual(ref.location, .init(message: "result-1", part: 1))
        func record(_ blocks: [JSON], id: String = "result-1", turn: JSON = .null) -> JSON {
            .object([
                "type": .string("user"), "uuid": .string(id), "turnId": turn, "sessionId": .string("s"),
                "message": .object(["content": .array(blocks)]),
            ])
        }
        let full = record([.null, result("build")])
        XCTAssertNil(try ref.resolve(full, session: "s").preview)
        XCTAssertThrowsError(try ref.resolve(full, session: "other"))
        for unexpected in [
            record([result("build")]), record([.null, result("build")], id: "unknown"),
            record([.null, result("build")], turn: .string("other")), record([.null, result("other")]),
            record([.null, .object(shortened)]), record([.null, text("not a result")]),
        ] {
            XCTAssertThrowsError(try ref.resolve(unexpected, session: "s"))
        }
    }

    func testOnlyTheFirstPlanCanInheritASavedDecision() throws {
        func decision(_ outcome: String?, name: String = "ExitPlanMode") throws -> Message {
            try XCTUnwrap(
                Message(
                    record: .object([
                        "type": .string("assistant"), "uuid": .string("plan"),
                        "planOutcome": outcome.map(JSON.string) ?? .null,
                        "message": .object(["content": .array([call("p", name: name)])]),
                    ])))
        }
        let rejected = try decision("rejected")
        XCTAssertEqual(Transcript([rejected]).entries.first?.steps.first?.output?.failed, true)
        XCTAssertEqual(try Transcript([decision("approved")]).entries.first?.steps.first?.output?.failed, false)
        XCTAssertNil(try Transcript([decision(nil)]).entries.first?.steps.first?.output)
        XCTAssertNil(try Transcript([decision("approved", name: "WebSearch")]).entries.first?.steps.first?.output)
        let real = try row("real", [result("p")], role: "user")
        XCTAssertEqual(Transcript([rejected, real]).entries.first?.steps.first?.output?.failed, false)
    }
}
