import XCTest

final class CodeSyntaxTests: XCTestCase {
    private func tokens(_ text: String, _ language: String) -> [String: CodeSyntax.Token] {
        let original = text as NSString
        var tokens = [String: CodeSyntax.Token]()
        var last = 0
        for span in CodeSyntax.spans(text, language: language) {
            XCTAssertGreaterThanOrEqual(span.range.location, last)
            XCTAssertLessThanOrEqual(NSMaxRange(span.range), original.length)
            XCTAssertNotNil(Range(span.range, in: text))
            tokens[original.substring(with: span.range)] = span.token
            last = NSMaxRange(span.range)
        }
        return tokens
    }

    func testSwiftEscapingCommentsAndNonASCII() {
        let colors = tokens(#"let test = "🗺️ \" // map"; let store = TileStore(123.4) // note"#, "Swift")
        XCTAssertEqual(colors["let"], .keyword)
        XCTAssertEqual(colors["TileStore"], .type)
        XCTAssertEqual(colors["123.4"], .number)
        XCTAssertEqual(colors[#""🗺️ \" // map""#], .string)
        XCTAssertEqual(colors["// note"], .comment)
    }

    func testCommonSnippetKindsAndUnknownLanguage() {
        XCTAssertEqual(tokens("fn main() { println!(\"hi\"); }", "rs")["println"], .function)
        XCTAssertEqual(tokens("echo $VALUE | sort -u", "bash")["-u"], .key)
        XCTAssertEqual(tokens("let title = true", "ts")["true"], .literal)
        XCTAssertEqual(tokens(#"{"status": false}"#, "json")[#""status""#], .key)
        XCTAssertEqual(tokens("def f(): # note", "py")["# note"], .comment)
        XCTAssertEqual(tokens("SeLeCt 3", "sql")["SeLeCt"], .keyword)
        XCTAssertEqual(tokens("@@ -3\n+new\n-old", "diff")["-old"], .deletion)
        XCTAssertTrue(tokens("let answer = 42", "unrecognized").isEmpty)
    }

    func testPreviewNeverCutsThroughGraphemesOrLosesTheFullText() {
        let multiline = "a\r\nb\r\nc"
        XCTAssertEqual(CodeExcerpt(multiline, lines: 2).preview, "a\r\nb")
        let oneLine = String(repeating: "😀", count: 20_000)
        let large = CodeExcerpt(oneLine, lines: 26)
        XCTAssertEqual(large.preview, String(oneLine.prefix(2_048)))
        XCTAssertTrue(large.needsViewer)
        XCTAssertTrue(large.expandable)
        XCTAssertTrue(CodeSyntax.spans(oneLine, language: "swift").isEmpty)
        let exact = CodeExcerpt("a\nb", lines: 2)
        XCTAssertFalse(exact.expandable)
        XCTAssertEqual(exact.lineCount, 2)
        XCTAssertFalse(CodeExcerpt("", lines: 1).expandable)
        let compact = CodeExcerpt(String(repeating: "{}", count: 4_000), lines: 10, wrapColumns: 40)
        XCTAssertTrue(compact.expandable)
        XCTAssertEqual(compact.preview.count, 400)
        XCTAssertEqual(CodeExcerpt("A\rB\rC", lines: 1).preview, "A")
    }

    func testIncompleteStreamingBlocksAndEscapes() {
        let partial = "```swift\nlet value = \"中"
        XCTAssertEqual(ReplyBlock.parse(partial).last, .code(language: "swift", source: "let value = \"中"))
        XCTAssertEqual(tokens("/* unfinished", "swift")["/* unfinished"], .comment)
        XCTAssertEqual(tokens("let a = \"x\\", "swift")["\"x\\"], .string)
        XCTAssertEqual(tokens("var x = \"\"\"hello\nworld\"\"\"", "swift")["\"\"\"hello\nworld\"\"\""], .string)
    }
}
