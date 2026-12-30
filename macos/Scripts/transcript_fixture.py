"""Saved CLI records for the isolated Mac UI flow. Tool calls are inert data."""
import json
import re
import uuid
from datetime import datetime, timedelta, timezone


def seed_transcript(home, *, history=False):
    saved = datetime.now(timezone.utc) - timedelta(minutes=4)

    def session(project, title, records, age=0):
        cwd = str(home / project)
        directory = home / "codex/sessions" / re.sub("[^A-Za-z0-9]", "-", cwd)
        directory.mkdir(exist_ok=True)
        identifier = str(uuid.uuid4())
        parent = None
        with (directory / f"{identifier}.jsonl").open("x", encoding="utf-8") as output:
            for index, (role, content) in enumerate(records):
                timestamp = saved + timedelta(seconds=index, hours=-age)
                message = dict(role=role, content=content)
                if role == "assistant":
                    message.update(id=f"msg_{index}", type="message", model="gpt-5")
                record = dict(type=role, uuid=str(uuid.uuid4()), sessionId=identifier, cwd=cwd,
                              parentUuid=parent, message=message, version="fake", entrypoint="sdk-cli",
                              timestamp=timestamp.isoformat(timespec="milliseconds").replace("+00:00", "Z"))
                print(json.dumps(record), file=output)
                parent = record["uuid"]
            print(json.dumps(dict(type="custom-title", customTitle=title, sessionId=identifier)), file=output)

    def prose(role, text):
        return role, [dict(type="text", text=text)]

    if history:
        rows = []
        for number in range(1, 91):
            rows.append(prose("user", f"Review milestone {number} in the map importer."))
            code = "\n".join(f"let tile{index} = Tile(id: {number * 10 + index})" for index in range(8))
            rows.append(prose("assistant", f"Stage {number} imported eight tiles.\n\n```swift\n{code}\n```\n\n"
                              f"Finished milestone {number}."))
        session("Atlas", "Importer history", rows)
        build = [prose("user", "Run the build checks.")]
        for number in range(1, 28):
            key = f"check-{number}"
            build.append(("assistant", [dict(type="tool_use", name="Bash", id=key,
                                             input={"command": f"check module-{number}"})]))
            failed = number == 25
            build.append(("user", [dict(type="tool_result", tool_use_id=key, content="Missing tile" if failed else "OK",
                                        exitCode=2 if failed else 0, is_error=failed)]))
        build.append(prose("assistant", "The check for module 25 failed."))
        session("Atlas", "Build checks", build, age=1)
        return

    rows = [prose("user", "Can we keep the map usable offline without downloading the same tile twice?"),
            prose("assistant", "I’ll trace the download path and check how the map handles a dropped connection.")]

    def tool(name, arguments, result, exit_code=0):
        key = f"tool_{len(rows)}"
        rows.append(("assistant", [dict(type="tool_use", id=key, name=name, input=arguments)]))
        response = dict(type="tool_result", tool_use_id=key, content=result, is_error=exit_code != 0)
        if name == "Bash":
            response["exitCode"] = exit_code
        rows.append(("user", [response]))

    tool("Bash", {"command": "rg -n 'fetchTile' Sources"},
         "Sources/TileStore.swift:18: func fetchTile\n" * 1800 + "End of saved output")
    tool("Read", {"file_path": "Sources/TileStore.swift"}, "func fetchTile(_ id: TileID) async throws -> Data")
    tool("WebSearch", {"query": "URLCache storage policy"}, "CachedURLResponse")
    tool("WebSearch", {"query": "Swift actor isolation"}, "Swift concurrency")
    tool("WebSearch", {"query": "Swift shared task cancellation"}, "Task cancellation")
    tool("mcp__workspace_memory__recall", {"topic": "offline-maps"}, "Keep downloaded tiles on this device.")
    rows.append(prose("assistant", "A second request can arrive before the first download finishes. I’ll add a "
                     "test for that race and check the offline fallback."))
    tool("Bash", {"command": "swift test --filter TileStoreTests"}, "Two requests for the same tile\n"
         "Expected 1 download, got 2.", 1)
    tool("Agent", {"description": "Review cancellation behavior"}, "The shared download should finish.")
    tool("Read", {"file_path": "Tests/TileStoreTests.swift"}, "func testSharedRequest() async throws")
    tool("Edit", {"file_path": "Sources/TileStore.swift", "old_string": "private var cache",
                  "new_string": "private var inFlight: [TileID: Task<Data, Error>] = [:]\n    private var cache"},
         "Updated TileStore.swift")
    tool("Bash", {"command": "swift test --filter TileStoreTests"}, "Passed 3 tests.")
    tool("Bash", {"command": "swift test"}, "\n".join([f"Passed check {i}" for i in range(1, 49)]))
    tool("Bash", {"command": "git diff --stat"}, "Sources/TileStore.swift | 12 ++++++++++++")
    rows.append(prose("assistant", """## Offline maps are ready

The tile cache now serves saved tiles immediately. If two views request the same missing tile, they share **one download** through `inFlight`.

```swift
actor TileStore {
    private var inFlight: [TileID: Task<Data, Error>] = [:]

    func tile(_ id: TileID) async throws -> Data {
        if let saved = cache[id] { return saved }
        if let pending = inFlight[id] { return try await pending.value }

        // Keep one download per tile.
        let task = Task { try await client.download(id) }
        inFlight[id] = task
        defer { inFlight[id] = nil }
        let data = try await task.value
        cache[id] = data
        return data
    }
}
```

### What changed

- Saved tiles stay available in airplane mode.
- A failed request clears its slot so the next attempt can retry.
- All **48 tests passed**, including the new concurrent request test."""))
    session("Atlas", "Offline map tiles", rows)
    for age, title in enumerate(("Walking directions", "Import saved places", "Review search results",
                                 "Transit map colors", "Sort routes by distance", "Share a shopping list"), 1):
        session("Atlas" if age < 5 else "Cart", title,
                [prose("user", title), prose("assistant", "Review complete.")], age=age)
