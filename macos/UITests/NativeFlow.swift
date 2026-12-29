import AppKit
import XCTest

@MainActor
final class NativeFlow: XCTestCase {
    private let testBundle = "local.exui.native.uitest"
    private let app = XCUIApplication()
    private var ownedApplication: NSRunningApplication?

    private func finishLaunch() {
        guard let ownedApplication else { return }
        if !ownedApplication.isTerminated, app.state != .notRunning { app.terminate() }
        self.ownedApplication = nil
    }
    private let root = URL(filePath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent()
    private var temporary: URL {
        URL(filePath: ProcessInfo.processInfo.environment["EXUI_TEST_FOLDER"] ?? "/missing-fixture")
    }
    private var folder: URL { temporary.appending(path: "Atlas") }

    private func screenshot(_ name: String) throws {
        if app.state == .runningBackground { app.activate() }
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 5))
        let window = app.windows.firstMatch
        Thread.sleep(forTimeInterval: 0.6)
        let bounds = try XCTUnwrap(NSScreen.screens.first?.frame)
        guard app.state == .runningForeground, window.exists, bounds.contains(window.frame),
            window.frame.width >= 800, window.frame.height >= 500
        else {
            throw NSError(domain: "Window lost focus or left the main display", code: 2)
        }
        let image = window.screenshot()
        let attachment = XCTAttachment(screenshot: image)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func launch(theme: String, surface: String = "Auto", standalone: Bool = false) throws {
        guard temporary.path.hasPrefix("/private/tmp/exui-mac-"),
            ProcessInfo.processInfo.environment["EXUI_TEST_BUNDLE"] == testBundle,
            NSRunningApplication.runningApplications(withBundleIdentifier: testBundle).isEmpty,
            FileManager.default.fileExists(atPath: temporary.appending(path: "data/control.sock").path)
        else {
            throw NSError(domain: "Run Scripts/ui-test.sh to start the isolated service", code: 1)
        }
        app.launchEnvironment = [
            "EXUI_TEST_WINDOW": theme == "Dark" ? "compact" : "desktop",
            "EXUI_DATA_DIR": temporary.appending(path: "data").path,
            "EXUI_LOG_DIR": temporary.appending(path: "logs").path,
            "CODEX_HOME": temporary.appending(path: "codex").path,
            "EXUI_CODEX_BIN": standalone
                ? "" : root.appending(path: "target/native-rust/aarch64-apple-darwin/release/fake-claude").path,
            "EXUI_AGY_BIN": temporary.appending(path: "agy-fixture").path, "SHELL": "/bin/sh",
        ]
        app.launchArguments = ["-theme", theme, "-surface", surface, "-ApplePersistenceIgnoreState", "YES"]
        app.launch()
        ownedApplication = try XCTUnwrap(
            NSRunningApplication.runningApplications(withBundleIdentifier: testBundle).first)
        app.activate()
        XCTAssertTrue(app.windows.firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["newSession"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["newSession"].isHittable)
    }

    private func containsText(_ text: String) -> XCUIElement {
        app.staticTexts.containing(NSPredicate(format: "label CONTAINS[c] %@ OR value CONTAINS[c] %@", text, text))
            .firstMatch
    }

    private func type(_ string: String, into identifier: String = "messageField") {
        let field = app.descendants(matching: .any).matching(identifier: identifier).firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.click()
        XCTAssertEqual(app.state, .runningForeground)
        field.typeText(string)
    }

    private func questionFlow() throws {
        type("question")
        app.typeKey(.return, modifierFlags: [])
        let review = app.buttons["Review request"].firstMatch
        XCTAssertTrue(review.waitForExistence(timeout: 10))
        review.click()
        XCTAssertTrue(app.staticTexts["Which color do you prefer?"].waitForExistence(timeout: 5))
        app.buttons["Blue"].firstMatch.click()
        try screenshot("Question")
        app.buttons["Submit answers"].firstMatch.click()
        XCTAssertTrue(containsText("You picked").waitForExistence(timeout: 8))
    }

    private func mentionFlow() throws {
        type("Check @read")
        let choice = app.buttons["Mention README.md"].firstMatch
        XCTAssertTrue(choice.waitForExistence(timeout: 5))
        try screenshot("Mentions")
        app.typeKey(.return, modifierFlags: [])
        let message = app.descendants(matching: .any).matching(identifier: "messageField").firstMatch
        XCTAssertTrue((message.value as? String)?.contains("Check @README.md") == true)
        XCTAssertFalse(choice.exists)
        app.typeKey("a", modifierFlags: .command)
        app.typeKey(.delete, modifierFlags: [])
        XCTAssertFalse(app.buttons["sendMessage"].firstMatch.isEnabled)
    }

    func testFileRewind() throws {
        continueAfterFailure = false
        defer { finishLaunch() }
        try launch(theme: "Light", standalone: true)
        let session = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Local file review"))
            .firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 8))
        session.click()
        let changes = app.buttons["showChanges"].firstMatch
        XCTAssertTrue(changes.waitForExistence(timeout: 5))
        XCTAssertTrue(changes.wait(for: \.isEnabled, toEqual: true, timeout: 8))
        changes.click()
        XCTAssertTrue(containsText("agy-note.txt").waitForExistence(timeout: 6))
        XCTAssertTrue(containsText("second-agy.txt").exists)
        try screenshot("Changes")
        app.buttons["showRewind"].firstMatch.click()
        let prompt = app.buttons["Prompt 1 · Write two sample notes"].firstMatch
        XCTAssertTrue(prompt.waitForExistence(timeout: 5))
        prompt.click()
        let review = app.buttons["confirmPreview"].firstMatch
        XCTAssertTrue(review.wait(for: \.isEnabled, toEqual: true, timeout: 8))
        XCTAssertTrue(containsText("Remove 2 lines").exists)
        try screenshot("Rewind")
        review.click()
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 5))
        cancel.click()
        for name in ["agy-note.txt", "second-agy.txt"] {
            XCTAssertTrue(FileManager.default.fileExists(atPath: temporary.appending(path: "Cart/" + name).path))
        }
        review.click()
        let apply = app.buttons["applyRewind"].firstMatch
        XCTAssertTrue(apply.waitForExistence(timeout: 5))
        apply.click()
        XCTAssertTrue(containsText("Files rewound").waitForExistence(timeout: 8))
        app.buttons["Done"].firstMatch.click()
        XCTAssertTrue(containsText("Write two sample notes").waitForExistence(timeout: 5))
    }

    func testProjectMemory() throws {
        continueAfterFailure = false
        defer { finishLaunch() }
        try launch(theme: "Light", standalone: true)
        let session = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Specialist review"))
            .firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 8))
        session.click()
        let team = app.buttons["agentTeam"].firstMatch
        XCTAssertTrue(team.waitForExistence(timeout: 5))
        XCTAssertTrue(team.wait(for: \.isEnabled, toEqual: true, timeout: 8))
        team.click()
        let memory = app.buttons["teamMemory"].firstMatch
        XCTAssertTrue(memory.waitForExistence(timeout: 5))
        memory.click()
        let add = app.buttons["newProjectNote"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 6))
        XCTAssertTrue(containsText("Local notes only").exists)
        add.click()
        type("Follow the review procedure.", into: "projectNoteText")
        type("README.md", into: "projectNoteSource")
        let include = app.descendants(matching: .any).matching(identifier: "includeProjectSource").firstMatch
        XCTAssertTrue(include.waitForExistence(timeout: 4))
        include.click()
        let save = app.buttons["saveProjectNote"].firstMatch
        XCTAssertFalse(save.isEnabled)
        app.buttons["Preview source"].firstMatch.click()
        XCTAssertTrue(containsText("Disposable native ExUI test project").waitForExistence(timeout: 5))
        XCTAssertFalse(save.isEnabled)
        let approve = app.descendants(matching: .any).matching(identifier: "approveProjectSource").firstMatch
        if !approve.isHittable {
            app.scrollViews["projectNoteEditor"].firstMatch.scroll(byDeltaX: 0, deltaY: -200)
        }
        approve.click()
        XCTAssertTrue(save.isEnabled)
        try screenshot("ApproveSource")
        save.click()
        XCTAssertTrue(containsText("Source text approved").waitForExistence(timeout: 5))
        XCTAssertTrue(containsText("Local notes only").exists)
        try screenshot("ProjectMemory")
        app.buttons["Edit"].firstMatch.click()
        XCTAssertTrue(save.waitForExistence(timeout: 5))
        XCTAssertFalse(save.isEnabled)
        app.buttons["cancelProjectNote"].firstMatch.click()
        XCTAssertTrue(containsText("Source text approved").waitForExistence(timeout: 5))
        add.click()
        XCTAssertTrue(save.waitForExistence(timeout: 5))
        XCTAssertFalse(save.isEnabled)
        app.buttons["cancelProjectNote"].firstMatch.click()
        XCTAssertTrue(containsText("Source text approved").waitForExistence(timeout: 5))
        app.buttons["Allow both accounts"].firstMatch.click()
        let cancel = app.buttons["cancelMemoryConfirmation"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 5))
        cancel.click()
        XCTAssertTrue(containsText("Local notes only").exists)
    }

    func testTeamReport() throws {
        continueAfterFailure = false
        defer { finishLaunch() }
        try launch(theme: "Light", standalone: true)
        let session = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Specialist review"))
            .firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 8))
        session.click()
        let openReport = app.buttons["Team report, Neon XHigh"].firstMatch
        XCTAssertTrue(openReport.waitForExistence(timeout: 8))
        XCTAssertTrue(containsText("Neon reviewed the workspace result").exists)
        openReport.click()
        XCTAssertTrue(containsText("Review evidence withheld").waitForExistence(timeout: 5))
        XCTAssertTrue(containsText("README.md").exists)
        try screenshot("TeamReport")
        let contents = app.scrollViews["teamReportContents"].firstMatch
        let specialist = contents.buttons["assignment-T1"].firstMatch
        XCTAssertTrue(specialist.waitForExistence(timeout: 4))
        specialist.click()
        contents.scroll(byDeltaX: 0, deltaY: -280)
        try screenshot("OpenedSpecialist")
        let helpful = app.buttons["feedback-T1-true"].firstMatch
        XCTAssertTrue(helpful.waitForExistence(timeout: 5))
        helpful.click()
        XCTAssertTrue(
            app.buttons.matching(NSPredicate(format: "label == 'Helpful' AND value == 'Selected'")).firstMatch
                .waitForExistence(timeout: 6))
        try screenshot("Specialist")
        app.buttons["Done"].firstMatch.click()
        app.typeKey("n", modifierFlags: .command)
        session.click()
        XCTAssertTrue(openReport.waitForExistence(timeout: 6))
        openReport.click()
        XCTAssertTrue(specialist.waitForExistence(timeout: 6))
        specialist.click()
        contents.scroll(byDeltaX: 0, deltaY: -280)
        XCTAssertTrue(
            app.buttons.matching(NSPredicate(format: "label == 'Helpful' AND value == 'Selected'")).firstMatch
                .waitForExistence(timeout: 5))
    }

    func testCompactQueue() throws {
        continueAfterFailure = false
        defer { finishLaunch() }
        try launch(theme: "Dark")
        let session = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Queue exercise")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 8))
        session.click()
        let review = app.buttons["Review request"].firstMatch
        XCTAssertTrue(review.waitForExistence(timeout: 8))
        type("Check 6")
        app.typeKey(.return, modifierFlags: [])
        let queue = app.scrollViews["messageQueue"].firstMatch
        XCTAssertTrue(queue.waitForExistence(timeout: 3))
        queue.scroll(byDeltaX: 0, deltaY: -480)
        let last = app.buttons["Cancel queued message 6"].firstMatch
        XCTAssertTrue(last.waitForExistence(timeout: 5))
        XCTAssertTrue(last.isHittable)
        XCTAssertTrue(review.isHittable)
        XCTAssertTrue(app.buttons["Stop turn"].firstMatch.isHittable)
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "messageField").firstMatch.isHittable)
        try screenshot("CompactQueue")
        XCTAssertTrue(last.isEnabled)
        last.click()
        let removed = last.waitForNonExistence(timeout: 4)
        try screenshot("QueueAfterCancel")
        XCTAssertTrue(removed)
        XCTAssertTrue(containsText("Check 5").waitForExistence(timeout: 4))
        XCTAssertTrue(review.isHittable)
        let restore = app.buttons["Restore draft"].firstMatch
        XCTAssertTrue(restore.isHittable)
        restore.click()
        let draft = app.descendants(matching: .any).matching(identifier: "messageField").firstMatch
        XCTAssertEqual(draft.value as? String, "Check 6")
        XCTAssertTrue(restore.waitForNonExistence(timeout: 3))
        XCTAssertTrue(review.isHittable)
    }

    private func openPanel(_ url: URL) {
        app.typeKey("g", modifierFlags: [.command, .shift])
        Thread.sleep(forTimeInterval: 0.45)
        XCTAssertEqual(app.state, .runningForeground)
        app.typeText(url.path)
        Thread.sleep(forTimeInterval: 0.6)
        app.typeKey(.return, modifierFlags: [])
        Thread.sleep(forTimeInterval: 0.4)
        app.typeKey(.return, modifierFlags: [])
    }

    private func attachmentFlow() throws {
        app.buttons["Attach images"].firstMatch.click()
        openPanel(temporary.appending(path: "ProjectMark.png"))
        let image = app.buttons["Preview ProjectMark.png"].firstMatch
        XCTAssertTrue(image.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["sendMessage"].firstMatch.isEnabled)
        image.click()
        XCTAssertTrue(app.buttons["Done"].waitForExistence(timeout: 5))
        try screenshot("Attachment")
        app.buttons["Done"].firstMatch.click()
        app.buttons["Remove ProjectMark.png"].firstMatch.click()
        XCTAssertFalse(app.buttons["sendMessage"].firstMatch.isEnabled)
    }

    private func teamFlow() throws {
        let team = app.buttons["agentTeam"].firstMatch
        XCTAssertTrue(team.waitForExistence(timeout: 5))
        team.click()
        let roles = app.buttons["Role directory"].firstMatch
        XCTAssertTrue(roles.waitForExistence(timeout: 12))
        XCTAssertTrue(app.buttons["Use team"].firstMatch.isEnabled)
        try screenshot("Team")
        roles.click()
        type("R1000", into: "roleSearch")
        let last = app.descendants(matching: .any).matching(identifier: "role-R1000").firstMatch
        XCTAssertTrue(last.waitForExistence(timeout: 5))
        XCTAssertFalse(app.descendants(matching: .any).matching(identifier: "role-R0001").firstMatch.exists)
        last.click()
        XCTAssertTrue(containsText("1 of 6 selected").waitForExistence(timeout: 5))
        try screenshot("Roles")
        app.typeKey(.escape, modifierFlags: [])
        app.buttons["Close team editor"].firstMatch.click()
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "compareMenu").firstMatch.exists)
    }

    private func comparisonFlow() throws {
        app.typeKey("n", modifierFlags: .command)
        type("Write a short cart test")
        let menu = app.descendants(matching: .any).matching(identifier: "compareMenu").firstMatch
        XCTAssertTrue(menu.waitForExistence(timeout: 6))
        menu.click()
        let two = app.menuItems["2 ways, side by side"].firstMatch
        XCTAssertTrue(two.waitForExistence(timeout: 5))
        two.click()
        XCTAssertTrue(containsText("use your quota").waitForExistence(timeout: 5))
        try screenshot("CompareComposer")
        app.buttons["sendMessage"].firstMatch.click()
        XCTAssertTrue(containsText("Trying 2 ways").waitForExistence(timeout: 12))
        let showFirst = app.buttons["showDiff1"].firstMatch
        let showSecond = app.buttons["showDiff2"].firstMatch
        XCTAssertTrue(showFirst.waitForExistence(timeout: 12) && showSecond.waitForExistence(timeout: 12))
        showFirst.click()
        showSecond.click()
        XCTAssertTrue(containsText("Prefer the smallest change").waitForExistence(timeout: 8))
        try screenshot("Compare")
        let keep = app.buttons["keepAttempt2"].firstMatch
        XCTAssertTrue(keep.isEnabled)
        keep.click()
        XCTAssertTrue(app.staticTexts["Keep attempt 2?"].waitForExistence(timeout: 6))
        app.buttons["Cancel"].firstMatch.click()
        XCTAssertTrue(keep.isEnabled)
        keep.click()
        app.buttons["confirmComparison"].firstMatch.click()
        XCTAssertTrue(containsText("You kept attempt 2").waitForExistence(timeout: 12))
        try screenshot("Kept")
    }

    func testFullAccess() throws {
        continueAfterFailure = false
        defer { finishLaunch() }
        try launch(theme: "Dark")
        let options = app.buttons["Options"].firstMatch
        let apply = app.buttons["Apply"].firstMatch
        let confirm = app.buttons["Allow Full Access"].firstMatch
        let enabled = containsText("Full access is active")
        let pending = containsText("Full access for the next session")
        func select(_ name: String, capture: Bool = false) throws {
            XCTAssertTrue(options.wait(for: \.isEnabled, toEqual: true, timeout: 8))
            options.click()
            let picker = app.popUpButtons.firstMatch
            XCTAssertTrue(picker.waitForExistence(timeout: 6))
            picker.click()
            let choice = app.menuItems[name].firstMatch
            if capture { try screenshot("PermissionMenu") }
            XCTAssertTrue(choice.waitForExistence(timeout: 3))
            choice.click()
            XCTAssertTrue(apply.wait(for: \.isEnabled, toEqual: true, timeout: 12))
            if capture { try screenshot("FullAccessChoice") }
            apply.click()
        }
        try select("Full access", capture: true)
        XCTAssertTrue(confirm.waitForExistence(timeout: 5))
        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(confirm.waitForNonExistence(timeout: 5))
        app.buttons["Cancel"].firstMatch.click()
        XCTAssertFalse(pending.exists)
        app.buttons["chooseFolder"].firstMatch.click()
        openPanel(folder)
        XCTAssertTrue(app.buttons["agentTeam"].firstMatch.waitForExistence(timeout: 6))
        type("Check the project")
        try select("Full access")
        XCTAssertTrue(confirm.waitForExistence(timeout: 5))
        try screenshot("FullAccessConfirmation")
        confirm.click()
        XCTAssertTrue(pending.waitForExistence(timeout: 5))
        XCTAssertFalse(enabled.exists)
        app.buttons["sendMessage"].firstMatch.click()
        let trust = app.buttons["Trust and send"].firstMatch
        XCTAssertTrue(trust.waitForExistence(timeout: 6))
        trust.click()
        XCTAssertTrue(containsText("You said").waitForExistence(timeout: 12))
        XCTAssertTrue(enabled.waitForExistence(timeout: 6))
        try screenshot("FullAccessActive")
        try select("Workspace")
        XCTAssertTrue(enabled.waitForNonExistence(timeout: 6))
        try select("Full access")
        XCTAssertTrue(confirm.waitForExistence(timeout: 6))
        confirm.click()
        XCTAssertTrue(enabled.waitForExistence(timeout: 6))
        try fullAccessBranch()
        app.typeKey("n", modifierFlags: .command)
        XCTAssertTrue(app.staticTexts["What should we work on?"].waitForExistence(timeout: 5))
        XCTAssertFalse(pending.exists)
        XCTAssertFalse(enabled.exists)
    }

    private func fullAccessBranch() throws {
        let actions = app.menuButtons["ellipsis.circle"].firstMatch
        XCTAssertTrue(actions.waitForExistence(timeout: 5))
        XCTAssertTrue(actions.wait(for: \.isEnabled, toEqual: true, timeout: 5))
        actions.click()
        let branch = app.menuItems["Branch conversation…"].firstMatch
        XCTAssertTrue(branch.waitForExistence(timeout: 5))
        branch.click()
        let picker = app.popUpButtons.firstMatch
        XCTAssertTrue(picker.waitForExistence(timeout: 5))
        XCTAssertTrue(picker.value as? String == "Read-only" || picker.title == "Read-only")
        picker.click()
        app.menuItems["Full access"].firstMatch.click()
        let create = app.buttons["Create branch"].firstMatch
        XCTAssertTrue(create.wait(for: \.isEnabled, toEqual: true, timeout: 6))
        create.click()
        let confirm = app.buttons["Allow Full Access"].firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 5))
        try screenshot("PermissionBranch")
        confirm.click()
        XCTAssertTrue(containsText("Full access requested").waitForExistence(timeout: 8))
        type("Check this branch")
        app.buttons["sendMessage"].firstMatch.click()
        XCTAssertTrue(containsText("You said").waitForExistence(timeout: 12))
        XCTAssertTrue(containsText("Full access is active").waitForExistence(timeout: 6))
    }

    func testWorkspace() throws {
        continueAfterFailure = false
        defer { finishLaunch() }
        try launch(theme: "Light")
        XCTAssertTrue(app.staticTexts["What should we work on?"].waitForExistence(timeout: 8))
        // A preceding sheet can leave the pointer over the attachment tooltip.
        let window = app.windows.firstMatch
        window.coordinate(withNormalizedOffset: CGVector(dx: 0.60, dy: 0.40)).hover()
        try screenshot("Home")
        app.buttons["Getting started"].firstMatch.click()
        XCTAssertTrue(app.buttons["Got it"].waitForExistence(timeout: 5))
        try screenshot("Guide")
        app.buttons["Got it"].firstMatch.click()
        app.buttons["Explain the project"].firstMatch.click()
        try screenshot("Draft")
        app.typeKey("b", modifierFlags: [.command, .shift])
        XCTAssertTrue(app.staticTexts["Session board"].waitForExistence(timeout: 5))
        try screenshot("Board")
        app.typeKey(",", modifierFlags: .command)
        XCTAssertTrue(app.staticTexts["Theme and surfaces"].waitForExistence(timeout: 5))
        try screenshot("Appearance")
        type("model", into: "settingsSearch")
        app.buttons["settings-Model & behavior"].firstMatch.click()
        XCTAssertTrue(containsText("gpt-5").waitForExistence(timeout: 10))
        try screenshot("Models")
        app.typeKey("n", modifierFlags: .command)
        app.buttons["Options"].firstMatch.click()
        XCTAssertTrue(app.staticTexts["Session options"].waitForExistence(timeout: 5))
        try screenshot("Options")
        app.typeKey(.escape, modifierFlags: [])
        app.buttons["chooseFolder"].firstMatch.click()
        openPanel(folder)
        let send = app.buttons["sendMessage"].firstMatch
        XCTAssertTrue(send.waitForExistence(timeout: 6))
        try screenshot("Chosen")
        try teamFlow()
        XCTAssertTrue(send.isEnabled)
        send.click()
        let trust = app.buttons["Trust and send"].firstMatch
        XCTAssertTrue(trust.waitForExistence(timeout: 6))
        try screenshot("Trust")
        app.buttons["Cancel"].firstMatch.click()
        XCTAssertTrue(send.isEnabled, "A cancelled trust request should keep the draft.")
        send.click()
        XCTAssertTrue(trust.waitForExistence(timeout: 6))
        trust.click()
        XCTAssertTrue(containsText("You said").waitForExistence(timeout: 12))
        try screenshot("Conversation")
        app.buttons["Session details"].firstMatch.click()
        XCTAssertTrue(containsText("Git branch").waitForExistence(timeout: 6))
        app.typeKey(.escape, modifierFlags: [])
        try attachmentFlow()
        try mentionFlow()
        try questionFlow()
        app.typeKey("k", modifierFlags: .command)
        XCTAssertTrue(app.buttons["Close search"].waitForExistence(timeout: 5))
        app.typeText("Explain")
        try screenshot("Search")
        app.typeKey(.escape, modifierFlags: [])
        app.typeKey("b", modifierFlags: [.command, .shift])
        XCTAssertTrue(app.staticTexts["Session board"].waitForExistence(timeout: 5))
        try screenshot("PopulatedBoard")
        try comparisonFlow()
        finishLaunch()
        try launch(theme: "Dark")
        XCTAssertTrue(app.staticTexts["Recent sessions"].waitForExistence(timeout: 10))
        app.activate()
        app.typeKey("b", modifierFlags: [.command, .shift])
        XCTAssertTrue(app.staticTexts["Session board"].waitForExistence(timeout: 5))
        try screenshot("BoardDark")
        app.typeKey("n", modifierFlags: .command)
        XCTAssertTrue(app.staticTexts["Recent sessions"].waitForExistence(timeout: 5))
        try screenshot("Dark")
        finishLaunch()
        try launch(theme: "Light", surface: "Solid")
        XCTAssertTrue(app.staticTexts["Recent sessions"].waitForExistence(timeout: 10))
        try screenshot("Solid")
    }
}
