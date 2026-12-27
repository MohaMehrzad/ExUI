#!/bin/bash
# Run from Finder after replacing the local application bundle.
set -euo pipefail
cd "$(dirname "$0")"
app="./ExUI.app/Contents/MacOS/ExUI"
/usr/bin/codesign --verify --strict ./ExUI.app
if [[ -e "$HOME/Library/LaunchAgents/local.exui.server.plist" ]]; then
  echo "The login item uses a separate copy of ExUI. Update that copy before restarting."
  exit 1
fi
if state="$("$app" status)"; then
  echo "$state"
  if [[ "$state" != *"http://localhost:7700 (0 live session(s), 0 terminal(s))." ]]; then
    echo "Left ExUI running. Finish any work and close live sessions and terminals before restarting."
    echo "For an idle chat, choose Session actions → Stop process. You can resume the chat later."
    exit 1
  fi
  # The worker makes a final decision under exclusive admission. Older
  # workers that cannot check installations must fail closed here.
  "$app" stop --if-idle
  for ((i=0; i<100; i++)); do
    if ! "$app" status >/dev/null; then break; fi
    sleep 0.25
  done
  if "$app" status >/dev/null; then
    echo "The previous server is still shutting down. Try again after it stops."
    exit 1
  fi
fi
"$app" open
"$app" status
