import Foundation

@main
struct FailureProbe {
    static func main() async {
        let directory = FileManager.default.currentDirectoryPath
        guard directory.hasPrefix("/private/tmp/exui-wire-"),
            ProcessInfo.processInfo.environment["HOME"] == directory
        else { exit(2) }
        let helper = URL(filePath: directory).appending(path: "fixture")
        let api = Backend(launcher: Launcher(executable: helper))
        do {
            _ = try await api.signIn()
            try await exercise(api)
            await api.shutdown()
        } catch {
            await api.shutdown()
            print("FAIL  \(error.localizedDescription)")
            exit(1)
        }
    }

    static func exercise(_ api: Backend) async throws {
        do {
            let _: JSON = try await api.read("redirect")
            throw BackendError.invalidResponse
        } catch BackendError.rejected(302, _, _) {
            print("PASS  Local transport refuses HTTP redirects")
        }
        do {
            _ = try await api.liveSettings("moved", savedIn: "/Original")
            throw BackendError.invalidResponse
        } catch BackendError.invalid(let message) where message.contains("project changed") {
            print("PASS  Full access preflight rejects a different folder in the saved session")
        }
        guard try await api.liveSettings("indexing", savedIn: "/Original") == nil else {
            throw BackendError.invalidResponse
        }
        print("PASS  An incomplete transcript can finish indexing before folder verification")
        do {
            _ = try await api.liveSettings("late-move", savedIn: "/Original")
            throw BackendError.invalidResponse
        } catch BackendError.invalid(let message) where message.contains("project changed") {
            print("PASS  A delayed folder mismatch stops the check without a write")
        }
        do {
            _ = try await api.liveSettings("missing", savedIn: "/Original")
            throw BackendError.invalidResponse
        } catch BackendError.invalid(let message) where message.contains("couldn’t verify") {
            print("PASS  A permanently missing saved folder prevents Full access")
        }
        do {
            _ = try await api.liveSettings("relocated", savedIn: "/Original")
            throw BackendError.invalidResponse
        } catch BackendError.invalid(let message) where message.contains("project changed") {
            print("PASS  A different live working folder prevents Full access")
        }
        let draftWithAccess = Draft(text: "follow-up", options: Launch(permissionMode: Launch.fullAccess))
        let message = Submission(
            session: "live", cwd: "/Original", draft: draftWithAccess, priority: "next", wasLive: true)
        do {
            _ = try await api.send(message)
            throw BackendError.invalidResponse
        } catch BackendError.uncertain {
            print("PASS  A live Full access message cannot grant access on relaunch or replay an uncertain send")
        }
        let context = ProjectMemory.Context(project: "/Example + Folder", scope: "fixture", revision: 8)
        var draft = MemoryDraft(context: context)
        draft.text = "Line one\nLine two\nLine three\nLine four\nLine five\nLine six\nEnd"
        draft.source = "README.md"
        draft.includeSource = true
        do {
            _ = try await api.previewSource(draft.anchor, in: context)
            throw BackendError.invalidResponse
        } catch BackendError.rejected(503, "memory_unavailable", _) {
            draft.bind(try await api.previewSource(draft.anchor, in: context))
            guard draft.preview?.contents.text == "Local source", !draft.approved else {
                throw BackendError.invalidResponse
            }
            print("PASS  A preview service error permits an explicit retry on the same draft")
        }
        draft.approved = true
        do {
            _ = try await api.changeMemory(.save(draft), in: context)
            throw BackendError.invalidResponse
        } catch BackendError.rejected(409, "changed_elsewhere", _) {
            draft.clearPreview()
            guard draft.note.hasSuffix("Line six\nEnd"), draft.preview == nil, !draft.approved else {
                throw BackendError.invalidResponse
            }
            print("PASS  A conflicting save keeps the note and clears the obsolete source approval")
        }
        let data = Data(
            #"{"canRewind":true,"previewToken":"version","filesChanged":["one"],"insertions":0,"deletions":1}"#
                .utf8)
        func plan(_ session: String) throws -> RewindPlan {
            let target = RewindTarget(
                session: session, epoch: 11, turn: .init(id: "turn", label: "Review the code"))
            return try RewindPlan(target: target, response: data)
        }
        do {
            try await api.rewind(plan("replaced"))
            throw BackendError.invalidResponse
        } catch BackendError.invalid {
            print("PASS  A replacement between preview and apply prevents the write")
        }
        do {
            try await api.rewind(plan("cleanup"))
            throw BackendError.invalidResponse
        } catch BackendError.uncertainRewind {
            print("PASS  A post-apply error instructs the user to inspect the working folder")
        }
    }
}
