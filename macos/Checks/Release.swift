import AppKit

/// Run the actual signed application. The other client observes its login and logout
/// through the existing Rust API, independently of the in-process UI test hooks.
@main
struct ReleaseCheck {
    @MainActor static func main() async {
        let env = ProcessInfo.processInfo.environment
        guard let home = env["HOME"], home.hasPrefix("/private/tmp/exui-mac-"),
            let bin = env["EXUI_TEST_EXECUTABLE"], bin.hasSuffix(".app/Contents/MacOS/exui"),
            env["EXUI_DATA_DIR"] == home + "/data", env["CODEX_HOME"] == home + "/codex",
            env["EXUI_CODEX_BIN"]?.hasSuffix("/fake-claude") == true, env["EXUI_AGY_BIN"] == "",
            FileManager.default.fileExists(atPath: home + "/data/control.sock")
        else {
            print("Use Scripts/check-release.sh.")
            exit(2)
        }
        let helper = URL(filePath: bin)
        let observer = Backend(launcher: Launcher(executable: helper))
        do {
            try await verify(observer, helper: helper, directory: home)
            await observer.shutdown()
        } catch {
            print("FAIL  \(error.localizedDescription)")
            await observer.shutdown()
            exit(1)
        }
    }

    @MainActor static func verify(_ observer: Backend, helper: URL, directory: String) async throws {
        func check(_ value: Bool, _ description: String) throws {
            guard value else { throw BackendError.invalid(description) }
            print("PASS  " + description)
        }
        func devices() async throws -> Int {
            try await observer.controlPage(.devices, project: nil).entries.count
        }
        let folder = helper.deletingLastPathComponent()
        let bundle = folder.deletingLastPathComponent().deletingLastPathComponent()
        let key = "local.exui.native"
        guard Bundle(url: bundle)?.bundleIdentifier == key,
            NSRunningApplication.runningApplications(withBundleIdentifier: key).isEmpty
        else { throw BackendError.invalid("Quit other copies of ExUI Native before this check.") }
        let version = try await observer.signIn().version
        try check(try await devices() == 1, "Only the test observer is signed in")
        let process = Process()
        process.executableURL = folder.appending(path: "ExUI Native")
        process.arguments = ["-ApplePersistenceIgnoreState", "YES"]
        process.currentDirectoryURL = URL(filePath: directory)
        process.standardInput = FileHandle.nullDevice
        try process.run()
        // If the fixture cancels this probe, reap only its own launched copy.
        signal(SIGTERM, SIG_IGN)
        let cancellation = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        cancellation.setEventHandler { if process.isRunning { process.terminate() } }
        cancellation.resume()
        defer {
            cancellation.cancel()
            if process.isRunning {
                process.terminate()
                process.waitUntilExit()
            }
        }
        let deadline = ContinuousClock.now + .seconds(20)
        while process.isRunning && ContinuousClock.now < deadline {
            if try await devices() == 2 { break }
            try await Task.sleep(for: .milliseconds(120))
        }
        guard process.isRunning,
            let application = NSRunningApplication(processIdentifier: process.processIdentifier),
            application.bundleIdentifier == key,
            application.bundleURL?.resolvingSymlinksInPath().path == bundle.resolvingSymlinksInPath().path
        else { throw BackendError.invalid("The expected test binary did not start.") }
        try check(try await devices() == 2, "The signed app joined the isolated Rust service")
        try check(try await observer.sessions().isEmpty, "Opening the window created no conversations")
        try check(application.terminate(), "The test instance accepted a normal Mac quit request")
        let limit = ContinuousClock.now + .seconds(15)
        while process.isRunning && ContinuousClock.now < limit { try await Task.sleep(for: .milliseconds(100)) }
        try check(!process.isRunning && process.terminationStatus == 0, "The native app exited cleanly")
        try check(try await devices() == 1, "Quit revoked the window's own device")
        try check(
            try await observer.identity().version == version, "The service and other client remained available")
    }
}
