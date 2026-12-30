#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p target/native-ui
case "${1:-all}" in
    all) flows=(testCompactQueue testTeamReport testFileRewind testProjectMemory testFullAccess testTranscript testLiveTranscript testLongHistory testWorkspace) ;;
    transcript) flows=(testTranscript) ;;
    live) flows=(testLiveTranscript) ;;
    history) flows=(testLongHistory) ;;
    permissions) flows=(testFullAccess) ;;
    team) flows=(testTeamReport) ;;
    rewind) flows=(testFileRewind) ;;
    memory) flows=(testProjectMemory) ;;
    queue) flows=(testCompactQueue) ;;
    workspace) flows=(testWorkspace) ;;
    *) echo 'Usage: macos/Scripts/ui-test.sh [all|queue|team|rewind|memory|permissions|transcript|live|history|workspace]' >&2; exit 2 ;;
esac
macos/Scripts/build-backend.sh --tests
if [[ "${1:-all}" =~ ^(all|queue|team|rewind|memory)$ ]]; then
    mkdir -p target/native-check
    swiftc -swift-version 6 -warnings-as-errors -target arm64-apple-macosx26.0 -module-cache-path "$PWD/target/native-cache" \
        macos/Core/*.swift macos/Checks/{UIFixture,RewindFixture}.swift -o target/native-check/ui-fixture
fi
for flow in "${flows[@]}"; do
    run="$(mktemp -d "$PWD/target/native-ui/run.XXXXXX")"
    echo "$flow results in $run"
    result=0
    python3 -B macos/Scripts/fixture.py xcodebuild -project macos/ExUIMac.xcodeproj \
        -scheme ExUIFlow -configuration Debug -destination 'platform=macOS,arch=arm64' \
        -only-testing:"ExUIFlow/NativeFlow/$flow" \
        EXUI_APP_ID=local.exui.native.uitest -collect-test-diagnostics never \
        -derivedDataPath target/native-ui-xcode -resultBundlePath "$run/Test.xcresult" test || result=$?
    if [[ -d "$run/Test.xcresult" ]]; then
        xcrun xcresulttool export attachments --path "$run/Test.xcresult" --output-path "$run/screenshots"
    fi
    if [[ $result -ne 0 ]]; then exit "$result"; fi
done
