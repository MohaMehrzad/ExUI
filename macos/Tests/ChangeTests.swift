import XCTest

final class ChangeTests: XCTestCase {
    private func history(_ json: String) throws -> SessionChanges {
        let rows = try JSONDecoder().decode([JSON].self, from: Data(json.utf8))
        return SessionChanges(rows: rows.compactMap(Message.init(record:)))
    }

    func testPartialHistoryCannotRewindToAMidTurnSteer() throws {
        let later = #"{"type":"user","uuid":"steer","turnId":"t","message":{"content":"Change the plan"}}"#
        let first = #"{"type":"user","uuid":"t","turnId":"t","message":{"content":"Original"}}"#
        XCTAssertTrue(try history("[\(later)]").turns.isEmpty)
        let loaded = try history("[\(first),\(later)]")
        XCTAssertEqual(loaded.turns, [.init(id: "t", label: "Original")])
    }

    func testIdenticalPromptsHaveDistinctReviewLabels() throws {
        let repeated = try history(
            """
            [
                {"type":"user","uuid":"a","message":{"content":"continue"}},
                {"type":"user","uuid":"b","message":{"content":"continue"}}
            ]
            """)
        XCTAssertEqual(repeated.turns.map(\.title), ["Prompt 1 · continue", "Prompt 2 · continue"])
    }

    func testEditsRequireSuccessfulResultsAndTheRightTurn() throws {
        let changes = try history(
            """
            [
                {"type":"user","uuid":"one","turnId":"one","message":{"content":"First"}},
                {"type":"assistant","uuid":"a","message":{"content":[
                    {"type":"tool_use","id":"edit","name":"Write","input":{"file_path":"/Cart/new","content":"pending"}},
                    {"type":"tool_use","id":"denied","name":"Edit","input":{"file_path":"/Cart/unmodified","old_string":"a","new_string":"b"}}
                ]}},
                {"type":"user","uuid":"b","message":{"content":[{"type":"tool_result","tool_use_id":"denied","is_error":true}]}},
                {"type":"user","uuid":"two","turnId":"two","message":{"content":"Next"}},
                {"type":"user","uuid":"c","message":{"content":[{"type":"tool_result","tool_use_id":"edit"}]}},
                {"type":"assistant","uuid":"d","message":{"content":[
                    {"type":"tool_use","id":"edit","name":"MultiEdit","input":{"file_path":"/Cart/file","edits":[
                        {"old_string":"a","new_string":"b"},{"old_string":"b","new_string":""}]}}
                ]}},
                {"type":"user","uuid":"e","message":{"content":[{"type":"tool_result","tool_use_id":"edit","is_error":false}]}}
            ]
            """)
        XCTAssertEqual(changes.failed, 1)
        XCTAssertEqual(changes.turns.map(\.id), ["one", "two"])
        XCTAssertEqual(changes.turns.map(\.label), ["First", "Next"])
        XCTAssertEqual(changes.files.count, 1)
        let file = try XCTUnwrap(changes.files.first)
        XCTAssertEqual(file.displayPath(in: "/Cart"), "file")
        XCTAssertEqual(file.displayPath(in: "/Car"), "/Cart/file")
        XCTAssertEqual(file.edits.map(\.after), ["b", ""])
        XCTAssertEqual(file.edits.compactMap(\.before), ["a", "b"])
    }

    func testRepeatedWritesRetainPreviousCompleteContent() throws {
        let changes = try history(
            """
            [
                {"type":"user","uuid":"prompt","message":{"content":"Write twice"}},
                {"type":"assistant","uuid":"a","message":{"content":[
                    {"type":"tool_use","id":"1","name":"Write","input":{"file_path":"a","content":"one"}},
                    {"type":"tool_use","id":"2","name":"Write","input":{"file_path":"a","content":"two"}}
                ]}},
                {"type":"user","uuid":"r","message":{"content":[
                    {"type":"tool_result","tool_use_id":"1"},{"type":"tool_result","tool_use_id":"2"},
                    {"type":"tool_result","tool_use_id":"2"}
                ]}}
            ]
            """)
        let file = try XCTUnwrap(changes.files.first)
        XCTAssertEqual(file.edits.count, 2)
        XCTAssertNil(file.edits.first?.before)
        XCTAssertEqual(file.edits.last?.before, "one")
        XCTAssertEqual(file.edits.last?.after, "two")
    }

    func testIncompleteOrRefusedRewindIsNeverActionable() throws {
        let target = RewindTarget(session: "a", epoch: 1, turn: .init(id: "t", label: "Work"))
        for json in [
            "{}",
            #"{"canRewind":false,"error":"Changed"}"#,
            #"{"canRewind":true,"filesChanged":["a"],"insertions":0,"deletions":1}"#,
            #"{"canRewind":true,"previewToken":"t","filesChanged":[],"insertions":0,"deletions":1}"#,
            #"{"canRewind":true,"previewToken":"t","filesChanged":["a","a"],"insertions":0,"deletions":1}"#,
            #"{"canRewind":true,"previewToken":"t","filesChanged":["a"],"insertions":0,"deletions":-1}"#,
        ] {
            XCTAssertThrowsError(try RewindPlan(target: target, response: Data(json.utf8)))
        }
        let valid = #"{"canRewind":true,"previewToken":"x","filesChanged":["a"],"insertions":0,"deletions":1}"#
        let first = try RewindPlan(target: target, response: Data(valid.utf8))
        let sameSize = valid.replacingOccurrences(of: #""x""#, with: #""z""#)
        let second = try RewindPlan(target: target, response: Data(sameSize.utf8))
        XCTAssertNotEqual(first, second)
        XCTAssertEqual(first.files, ["a"])
    }
}
