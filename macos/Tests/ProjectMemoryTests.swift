import XCTest

final class ProjectMemoryTests: XCTestCase {
    private let context = ProjectMemory.Context(project: "/Cart", scope: "checkout", revision: 2)

    func testProjectFileApprovalIsBoundToRevisionAndSource() throws {
        var draft = MemoryDraft(context: context)
        draft.text = "  An approved note.  "
        draft.source = "README.md"
        draft.includeSource = true
        let preview = ProjectMemory.Preview(
            context: context, path: "README.md", contents: .init(text: "Text", digest: "v"))
        draft.bind(preview)
        XCTAssertThrowsError(try ProjectMemory.Change.save(draft).body(for: context))
        draft.approved = true
        let request = try ProjectMemory.Change.save(draft).body(for: context)
        XCTAssertEqual(request["text"], .string("An approved note."))
        XCTAssertEqual(request["sourceDigest"], .string("v"))
        XCTAssertEqual(request["expectedRevision"], .integer(2))
        XCTAssertEqual(request["includeSource"], .bool(true))
        XCTAssertFalse(request.values.contains(.string("Text")))
        let later = ProjectMemory.Context(project: "/Cart", scope: "checkout", revision: 3)
        XCTAssertThrowsError(try ProjectMemory.Change.save(draft).body(for: later))
        draft.source = "new.md"
        XCTAssertNil(draft.preview)
        XCTAssertFalse(draft.approved)
        draft.bind(preview)
        XCTAssertNil(draft.preview)
        draft.source = "README.md"
        XCTAssertThrowsError(try ProjectMemory.Change.save(draft).body(for: context))
        draft.bind(preview)
        draft.approved = true
        draft.includeSource = false
        XCTAssertNil(draft.preview)
        XCTAssertFalse(draft.approved)
        XCTAssertNil(try ProjectMemory.Change.save(draft).body(for: context)["sourceDigest"])
    }

    func testNoteSizeUsesUTF8AndFilesStayRelative() throws {
        var draft = MemoryDraft(context: context)
        draft.text = String(repeating: "🌿", count: 500)
        XCTAssertNil(draft.issue)
        draft.text += "x"
        XCTAssertNotNil(draft.issue)
        draft.text = "Tree"
        for path in [
            "/other/project", "./file", "../shared", ".env", "sub/.env", "dir//file", "a\\b", "a\nb",
            String(repeating: "x", count: 513),
        ] {
            XCTAssertFalse(MemoryDraft.validPath(path), path)
        }
        draft.related = "one\ntwo\nthree"
        XCTAssertNotNil(draft.issue)
        draft.source = "examples/notes.md"
        XCTAssertNil(draft.issue)
        draft.related += "\nfour"
        XCTAssertNotNil(draft.issue)
        draft.related = "one\none"
        XCTAssertNotNil(draft.issue)
        draft.related = "examples/notes.md"
        XCTAssertNotNil(draft.issue)
    }

    func testCreateReceiptMustPreserveEarlierNotesAndReturnAFreshID() {
        func entry(_ id: String, _ revision: Int64) -> ProjectMemory.Entry {
            .init(
                id: id, text: "Reviewed", revision: revision, expiresAt: 1000, status: .current, anchor: nil,
                dependencies: [], includeSource: false, sourceDigest: nil)
        }
        let old = entry("old", 1)
        let initial = ProjectMemory(scope: "a", revision: 1, chatgpt: false, antigravity: false, entries: [old])
        let page = initial.context(for: "/Cart")
        var edit = MemoryDraft(context: page)
        edit.text = "Reviewed"
        let change = ProjectMemory.Change.save(edit)
        func valid(_ entries: [ProjectMemory.Entry], shared: Bool = false) -> Bool {
            change.matches(
                .init(scope: "a", revision: 2, chatgpt: shared, antigravity: shared, entries: entries), in: page)
        }
        let new = entry("new", 2)
        XCTAssertTrue(valid([new, old]))
        XCTAssertFalse(valid([new]))
        XCTAssertFalse(valid([entry("old", 2), old]))
        XCTAssertFalse(valid([entry("old", 2), entry("another", 1)]))
        XCTAssertFalse(valid([entry(" ", 2), old]))
        XCTAssertFalse(valid([new, old], shared: true))
    }

    func testSharingReceiptChecksBothAccountsAndExactCheckout() throws {
        let policy = ProjectMemory.Change.sharing(true)
        let request = try policy.body(for: context)
        XCTAssertEqual(request["action"], .string("policy"))
        XCTAssertEqual(request["chatgpt"], .bool(true))
        XCTAssertEqual(request["antigravity"], .bool(true))
        func result(_ scope: String = "checkout", revision: Int64 = 3, enabled: Bool = true) -> ProjectMemory {
            ProjectMemory(scope: scope, revision: revision, chatgpt: true, antigravity: enabled, entries: [])
        }
        XCTAssertTrue(policy.matches(result(), in: context))
        XCTAssertFalse(policy.matches(result("elsewhere"), in: context))
        XCTAssertFalse(policy.matches(result(revision: 4), in: context))
        XCTAssertFalse(policy.matches(result(enabled: false), in: context))
    }
}
