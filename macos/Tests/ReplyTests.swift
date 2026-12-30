import XCTest

final class ReplyTests: XCTestCase {
    func testSoftBreaksAndHardBreaksSurviveInOneParagraph() throws {
        let input = "**Source**\nMap.swift  \nTile.swift\n`Cache.swift`"
        guard case .prose(let content, _) = ReplyBlock.parse(input).first else {
            return XCTFail("Missing reply")
        }
        XCTAssertEqual(String(content.characters), "Source\nMap.swift\nTile.swift\nCache.swift")
        XCTAssertTrue(content.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
        XCTAssertTrue(content.runs.contains { $0.inlinePresentationIntent?.contains(.code) == true })
    }

    func testStructureSurvivesMarkupAndNestedLists() throws {
        let source = """
            ## Results

            1. First **choice**
            2. Second
               - **Nested** option

            > Quote with `inline code`

            ---

            ```swift
            let text = "```"
            ```
            """
        let blocks = ReplyBlock.parse(source)
        XCTAssertEqual(blocks.count, 7)
        let styles = blocks.compactMap { block -> ReplyBlock.Style? in
            guard case .prose(_, let style) = block else { return nil }
            return style
        }
        XCTAssertEqual(styles.map(\.marker), [nil, "1.", "2.", "•", nil])
        XCTAssertEqual(styles.map(\.depth), [0, 1, 1, 2, 0])
        XCTAssertEqual(styles.first?.heading, 2)
        XCTAssertEqual(styles.last?.quoted, true)
        XCTAssertTrue(blocks.contains(.rule))
        XCTAssertEqual(blocks.last, .code(language: "swift", source: "let text = \"```\""))
    }

    func testTableAndAdjacentProse() throws {
        let blocks = ReplyBlock.parse(
            """
            | Option | Result |
            |---|---|
            | One | **Ready** |
            | Two | |

            Finished
            """)
        guard case .table(let rows) = blocks.first else {
            XCTFail("Missing table")
            return
        }
        XCTAssertEqual(
            rows.map { $0.map { String($0.characters) } },
            [["Option", "Result"], ["One", "Ready"], ["Two", ""]])
        XCTAssertEqual(blocks.count, 2)
    }

    func testListContinuationDoesNotRepeatAParentMarker() {
        let blocks = ReplyBlock.parse("1. Parent\n   - Child\n\n   More parent text")
        let labels = blocks.compactMap { block -> String? in
            if case .prose(_, let style) = block { return style.marker }
            return nil
        }
        XCTAssertEqual(labels, ["1.", "•"])
    }

    func testLinksAndRemoteImagesDoNotTriggerExternalLoads() throws {
        let blocks = ReplyBlock.parse(
            "[docs](https://example.org) ![chart](https://example.org/image.png) [file](file:///tmp/report) [command](app://run) [script](javascript:open) [login](https://user:pass@example.org)"
        )
        guard case .prose(let text, _) = blocks.first else {
            XCTFail("Missing prose")
            return
        }
        XCTAssertTrue(String(text.characters).contains("chart"))
        XCTAssertTrue(text.runs.allSatisfy { $0.imageURL == nil })
        XCTAssertEqual(text.runs.compactMap { $0.link?.absoluteString }, ["https://example.org"])
    }

    func testPlainTextFallbackForOversizedOutputAndEmptyContent() {
        XCTAssertTrue(ReplyBlock.parse("").isEmpty)
        let source = String(repeating: "é", count: 140_000)
        XCTAssertEqual(ReplyBlock.parse(source), [.prose(AttributedString(source), .init())])
    }

    func testFeedbackRefusesAmbiguousSpecialistsAndCrossTurnUpdates() throws {
        func json(_ value: String) throws -> JSON { try JSONDecoder().decode(JSON.self, from: Data(value.utf8)) }
        let raw = #"{"model":"m","state":"done"}"#
        let agent = try json(raw)
        let review = TeamReview(
            try json(
                """
                {"turnId":"t","messageId":"a","clientUuid":"c","revision":3,"finishedAt":3,"agents":[\(raw),\(raw)]}
                """))
        XCTAssertThrowsError(try review.rating(agent, helpful: true))
        for other in [
            #"{"turnId":"x","messageId":"a","clientUuid":"c","revision":4}"#,
            #"{"turnId":"t","messageId":"b","clientUuid":"c","revision":4}"#,
            #"{"turnId":"t","messageId":"a","clientUuid":"z","revision":4}"#,
        ] {
            XCTAssertFalse(TeamReview(try json(other)).newer(than: review))
        }
        let reviewer = try json(#"{"state":"blocked","stage":"review","evidence":["Needs a test"]}"#)
        XCTAssertEqual(TeamReview.state(reviewer), "Changes requested")
    }

    func testReportFollowsLiveProgressThroughPersistenceAndStop() throws {
        func parse(_ source: String) throws -> JSON {
            try JSONDecoder().decode(JSON.self, from: Data(source.utf8))
        }
        let planning = TeamReview(try parse(#"{"clientUuid":"a","revision":0,"phase":"planning"}"#))
        let running = try parse(#"{"clientUuid":"a","revision":0,"phase":"executing"}"#)
        let saved = try parse(
            #"{"clientUuid":"a","revision":0,"phase":"complete","finishedAt":5,"messageId":"m","turnId":"t","answer":"Reviewed"}"#
        )
        var chat = Conversation(id: "session")
        chat.team = running
        XCTAssertEqual(chat.latest(planning).phase, "Working in the project")
        chat.stopped()
        XCTAssertNil(chat.team)
        func page(team: JSON, turn: String = "t") -> TranscriptPage {
            let row: JSON = .object([
                "type": .string("assistant"), "uuid": .string("m"), "turnId": .string(turn),
                "team": team, "message": .object(["content": .string("Unreviewed")]),
            ])
            return TranscriptPage(
                records: [row], hasMore: false, cursor: nil, cursorReset: nil, model: nil, effort: nil,
                warning: nil)
        }
        chat.merge(page(team: saved), older: false)
        chat.team = try parse(#"{"clientUuid":"b","revision":0,"phase":"planning"}"#)
        XCTAssertEqual(chat.latest(planning).phase, "Complete")
        chat.merge(page(team: .null), older: false)
        XCTAssertEqual(chat.rows.first?.visibleText, "Reviewed")
        var partial = saved.fields
        partial["phase"] = .string("partial")
        partial["answer"] = .string("Earlier answer")
        chat.merge(page(team: .object(partial)), older: false)
        XCTAssertEqual(chat.rows.first?.visibleText, "Reviewed")
        chat.merge(page(team: .null, turn: "another"), older: false)
        XCTAssertEqual(chat.rows.first?.visibleText, "Unreviewed")
    }

    func testLegacyReportRequiresBothDurableKeys() throws {
        let old = TeamReview(.object(["messageId": .string("m"), "turnId": .string("t")]))
        let saved = TeamReview(
            .object([
                "clientUuid": .string(""), "messageId": .string("m"),
                "turnId": .string("t"), "revision": .integer(1),
            ]))
        XCTAssertTrue(saved.newer(than: old))
        XCTAssertFalse(saved.sameRun(as: TeamReview(.object(["messageId": .string("m")]))))
        XCTAssertFalse(
            saved.sameRun(as: TeamReview(.object(["turnId": .string("t"), "messageId": .string("x")]))))
        XCTAssertFalse(TeamReview(.null).sameRun(as: TeamReview(.null)))
    }
}
