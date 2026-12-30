# ExUI Native for Mac

This is a separate Apple silicon app for macOS 26 and later. It opens a SwiftUI window, uses Apple’s Liquid Glass and connects to the existing ExUI Rust service. Opening the original **ExUI.app** still launches the browser client. Both clients can follow the same local conversations.

**[Download 0.1.2 for Apple silicon](https://github.com/MohaMehrzad/ExUI/releases/download/native-v0.1.2/ExUI-Native-0.1.2-arm64.dmg)** · [Checksum](https://github.com/MohaMehrzad/ExUI/releases/download/native-v0.1.2/SHA256SUMS.txt) · [Release notes](https://github.com/MohaMehrzad/ExUI/releases/tag/native-v0.1.2)

This preview uses an ad hoc signature. It has no Developer ID signature or Apple notarization. Gatekeeper rejected the copied app on the test Mac. Read [Apple’s guidance](https://support.apple.com/en-us/102445) or [build locally](#build-from-source).

[![ExUI Native home with a folder picker and a message composer](Previews/Home.png)](Previews/Home.png)

## Install the DMG

1. Download the DMG and checksum above into a folder together, separate from any browser release. In Terminal, change to that folder and run `shasum -a 256 -c SHA256SUMS.txt`. Stop if the result differs from `ExUI-Native-0.1.2-arm64.dmg: OK`.
2. Double-click the DMG. Drag **ExUI Native.app** onto **Applications**, then eject **ExUI Native**. Leave **ExUI.app** in place if you also use the browser launcher.
3. Sign in to at least one [supported CLI](../README.md#check-your-mac) and open **ExUI Native** from Applications. Xcode and Rust are only needed to build from source.
4. To check the connection without using provider quota, open a saved session. Choose **Help → Open ExUI in Browser** and compare its history. On a fresh installation, you can open **Options** and inspect the permissions without sending a prompt.

This DMG contains **ExUI Native 0.1.2 (build 5)** with the [new conversation view](#reading-code-and-tool-activity) and the **0.5.6** Rust service. See [updating the Mac app](../docs/UPDATES.md#exui-native) for replacement and rollback.

## First session and shortcuts

For a new chat, choose a folder and select **Explain the project** to fill in the prompt. Review **Options** before pressing Return. The first send to a new folder asks you to confirm the exact path. Only trust projects whose settings, hooks and tools you are willing to run. The app uses the installed Codex or Antigravity provider through Rust. Normal use can send content to that provider and consume quota.

| Action | Where to find it |
| --- | --- |
| New session, search, board | ⌘N · ⌘K · ⇧⌘B |
| Toggle sidebar, refresh | ⌃⌘S · ⌘R |
| Pin, rename or archive | Control-click a session in the sidebar. The archive button at the bottom opens saved conversations that can be restored. |
| Select a model, effort or permissions | **Options** or the model name in the composer |
| Insert a file reference | Type `@` in a trusted project. Navigate with the arrows, choose with Return or Tab, dismiss with Escape. |
| Send, queue or recover a draft | Return or ⌘Return. Follow-ups can queue during a turn. Restoring a cancelled draft leaves it unsent. |
| Review edits and undo supported changes | **Changes → Rewind…** in an idle chat. Select a prompt, inspect the file list, then confirm explicitly. |
| Branch, copy ID, export, stop the process | Session actions in the chat header. Stopping a turn and stopping a process are separate actions. |
| Work with specialists | Choose **Team** in a selected folder. Select a lead, automatic or manual routing, roles, a workspace model and sharing options. |
| Approve project knowledge | **Team → Manage memory** in a trusted folder. Note approval and account sharing have separate controls. |
| Try alternatives | Choose a Git checkout and select 2–4 ways in a new solo session. Compare the isolated diffs before keeping one or discarding them. |
| Change appearance or inspect settings | ⌘, opens **Control Center**. Choose **Appearance** to change theme, surface, message spacing or code display. |
| Open the full web client | **Help → Open ExUI in Browser** |

### Full access

[Permission menu](Previews/PermissionMenu.png) · [Confirmation](Previews/FullAccessConfirmation.png) · [Active session](Previews/FullAccessActive.png)

On the Mac, open **Options** in the composer (or click the current model or mode). Choose **Permissions → Full access → Apply**, then **Allow Full Access**. To cancel, press Escape. The choice is available to local users with permission to change session modes. Wait for an active turn to finish before switching.

**Full access** lets the agent run commands, use the network and edit files outside the project without asking. **No prompts** keeps workspace limits in place. To turn Full access off, choose **Workspace** or **Read-only** and click **Apply**.

The composer distinguishes a choice for the next launch from an active session. Folder trust remains separate. A new branch needs its own confirmation. For a comparison, choose the number of sessions first. Changing that count, changing folders or leaving the draft clears the pending choice. Starting a new session never copies Full access from the previous one. A stopped process needs a fresh choice to resume with Full access.

### Reading code and tool activity

[See the same chat before and after](Verification.md#native-chat-in-012).

- **Check progress.** Click an activity summary between messages. Each command, search or edit opens with its own result. Failures stay visible when the group is closed. For groups over 12 actions, **Only show failures** filters the list when a failure exists.
- **Answer a request.** A raised hand means the session is waiting for you. Choose **Review request** to respond. You can still queue another message or stop the turn.
- **Read code.** Use **Wrap** to switch between wrapping and horizontal scrolling. Drag across lines to select text. **Copy** copies the whole block without line numbers, even when some lines are folded. The expand icon opens a larger viewer. Press **⌘F** there to find text.
- **Review edits.** Open an edit for its before and after snippets. Choose **Show full input** for the original arguments. The **Changes** window uses the same snippets for successful edits.
- **Inspect long results.** When the server supplies a partial result, **Copy preview** copies only that portion. Choose **Load full output** to request the saved record, then **Open full text** to read a large result separately.
- **Keep your place.** Scroll up to pause following. Use the down arrow to return to the latest reply. The app respects the Mac’s Reduce Motion setting for custom animations.

### Working alongside the browser

For a first check without sending a message, open an existing session in both windows and compare its title and saved history. **Changes** lists completed edits reported by that chat. **Session details** shows the project and Git status. Closing the native window leaves running turns available in the browser. Save any unsent text before quitting.

If another client changes permissions, review the current mode in **Options** before sending. If a send or file action has an uncertain result, check the saved conversation and working folder before trying again. The native app never retries an unconfirmed write automatically.

## Build from source

[Xcode project](ExUIMac.xcodeproj) · [Architecture and sources](Design.md) · [Verification and test commands](Verification.md)

Use a full Xcode installation with the macOS 26 SDK or newer selected, the Apple silicon Rust toolchain, Git, Node 22+ and pnpm 9.15+. The repository expects Rust 1.92+. No paid provider account is needed to build. For the published preview, start in a fresh directory. Skip the first two commands if you already have a checkout.

```sh
git clone --branch native-v0.1.2 --depth 1 https://github.com/MohaMehrzad/ExUI.git
cd ExUI
macos/Scripts/build.sh
open "target/native-app/ExUI Native.app"
```

To work in Xcode, run `open macos/ExUIMac.xcodeproj`, select **ExUIMac → My Mac** and press ⌘R for Debug. ⌘U runs the unit tests. The build script creates the local Release app without installing it in Applications.

- On the first build the script creates the original web export if it is missing. The unchanged Rust server embeds that export to keep browser access working. Use `macos/Scripts/build.sh --refresh-web` after web changes.
- Xcode copies and signs the native helper built by Cargo. Run `macos/Scripts/build-backend.sh` after Rust changes or after cleaning Cargo outputs. The Swift build expects that product at `target/native-rust/aarch64-apple-darwin/release/exui`. There is no requirement for Node, pnpm, Cargo or Xcode at app runtime.
- The shared Xcode project is included. To add, remove or move sources, first build the helper, then run `(cd macos && xcodegen generate)` from the root. The project specification is [project.yml](project.yml). XcodeGen 2.44.1 was used here.
- The icon, folder artwork and typefaces are packaged. To regenerate from the original web assets after installing its locked dependencies, use `python3 macos/Scripts/assets.py` with FontTools, Brotli and `rsvg-convert`. Both font licenses are included in [Resources](Resources).
- UI automation has its own scheme, bundle identifier and disposable homes. Use the [test script](Verification.md) for those flows.

### Create a disk image

From a clean checkout, run `macos/Scripts/package-dmg.sh`. It rebuilds the web export, Rust helper and SwiftUI app, removes local build paths from the binaries, and creates a compressed DMG with an Applications shortcut. It checks the mounted image, compares the copied app with the build, verifies both signatures and writes the DMG and `SHA256SUMS.txt` under `target/native-dist/<version>/`. Move any previous output first. This command does not upload files, notarize the app or update the private feed.

## Scope and limitations

The native preview covers the home view, sessions, sidebar, search, board, archive, streamed chat, Markdown and code, images, file mentions, questions, approvals, team reports and feedback, project memory, branches, comparisons, rewind, exports, usage and appearance. See [the captured windows](Verification.md#rendered-interface).

The default surface uses system Liquid Glass. **Liquid** switches the custom surfaces to clear glass, **Frosted** uses regular material and **Solid** uses an opaque background. Increased contrast or reduced transparency overrides custom glass. The window supports a compact layout and a collapsible sidebar. Native menus, alerts, sheet sizes and traffic lights differ from the web client.

Control Center presents 15 sections. Most server configuration pages are for inspection. Use the browser for full configuration editing, device administration, integrated terminals, extension installation and features absent from the native controls.

Drafts and login cookies live in memory. Quitting normally ends this window’s login. The Rust service and other clients continue running. Forced termination can leave a device record that you can remove in the browser. If the active server is incompatible, finish active work before switching it. The native client targets ExUI 0.5.6 and accepts later 0.5 patch versions. Only 0.5.6 was exercised here.
