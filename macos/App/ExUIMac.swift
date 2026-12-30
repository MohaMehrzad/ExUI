import SwiftUI

@MainActor final class AppDelegate: NSObject, NSApplicationDelegate {
    var store: WorkspaceStore?
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let store else { return .terminateNow }
        self.store = nil
        Task {
            await store.shutdown()
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }
}

@main
struct ExUIApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var store: WorkspaceStore
    @AppStorage("theme") private var theme = Theme.system

    init() {
        Brand.registerFonts()
        let executable = Bundle.main.bundleURL.appending(path: "Contents/MacOS/exui")
        _store = State(initialValue: WorkspaceStore(backend: Backend(launcher: Launcher(executable: executable))))
    }

    var body: some Scene {
        Window("ExUI", id: "workspace") {
            WorkspaceView()
                .environment(store)
                .preferredColorScheme(theme.scheme)
                .font(Brand.font())
                .frame(minWidth: 820, minHeight: 540)
                .onAppear {
                    delegate.store = store
                    store.start()
                }
                #if DEBUG
                    .background(TestWindowPlacement())
                #endif
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 1440, height: 900)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Session") { store.navigate(.home) }.keyboardShortcut("n")
                Button("Search Sessions…") { store.searchOpen = true }.keyboardShortcut("k")
            }
            CommandGroup(replacing: .appSettings) {
                Button("Control Center…") { store.navigate(.control) }.keyboardShortcut(",")
            }
            CommandGroup(after: .toolbar) {
                Button("Toggle Sidebar") { store.sidebar.toggle() }.keyboardShortcut(
                    "s", modifiers: [.control, .command])
                Button("Session Board") { store.navigate(.board) }.keyboardShortcut(
                    "b", modifiers: [.shift, .command])
                Button("Refresh") { store.reload() }.keyboardShortcut("r")
            }
            CommandGroup(replacing: .help) {
                Button("Getting Started") { store.guideOpen = true }
                Button("Open ExUI in Browser") { store.perform { try await $0.openWeb() } }
            }
        }
    }
}

#if DEBUG
    // Keep restored window positions out of test launches. Use a portrait screen
    // for the narrow transcript check when one is connected.
    private struct TestWindowPlacement: NSViewRepresentable {
        final class Anchor: NSView {
            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                guard let window, let main = NSScreen.screens.first,
                    let size = ProcessInfo.processInfo.environment["EXUI_TEST_WINDOW"]
                else { return }
                let portrait = NSScreen.screens.first {
                    $0.frame.height > $0.frame.width && $0.frame.width >= 1080
                }
                let screen = size == "portrait" ? portrait ?? main : main
                let target =
                    switch size {
                    case "portrait": CGSize(width: 1080, height: 1920)
                    case "compact": CGSize(width: 900, height: 620)
                    default: CGSize(width: 1440, height: 900)
                    }
                DispatchQueue.main.async {
                    let bounds =
                        size == "portrait" ? screen.visibleFrame : screen.visibleFrame.insetBy(dx: 12, dy: 12)
                    let width = min(bounds.width, target.width)
                    let height = min(bounds.height, target.height)
                    // AppKit constrains height to the current screen when sizing a window.
                    if window.screen != screen { window.setFrameOrigin(bounds.origin) }
                    window.setFrame(
                        NSRect(
                            x: bounds.midX - width / 2, y: bounds.midY - height / 2,
                            width: width, height: height
                        ).integral, display: true)
                    window.makeKeyAndOrderFront(nil)
                }
            }
        }
        func makeNSView(context: Context) -> NSView { Anchor() }
        func updateNSView(_ view: NSView, context: Context) {}
    }
#endif

struct WorkspaceView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reducedMotion
    var body: some View {
        @Bindable var store = store
        ZStack {
            WorkspaceField()
            HStack(spacing: 0) {
                // Keep the sidebar mounted so folding it preserves groups and scroll position.
                Sidebar().frame(width: Brand.sidebarWidth)
                    .padding(.leading, 11).padding(.top, 29).padding(.bottom, 11)
                    .offset(x: store.sidebar ? 0 : -Brand.sidebarWidth - 11)
                    .frame(width: store.sidebar ? Brand.sidebarWidth + 11 : 0, alignment: .leading)
                    .allowsHitTesting(store.sidebar)
                    .disabled(!store.sidebar)
                    .accessibilityHidden(!store.sidebar)
                VStack(spacing: 0) {
                    ZStack {
                        Color.clear.contentShape(Rectangle()).gesture(WindowDragGesture())
                        HStack {
                            if !store.sidebar {
                                IconButton(label: "Show sidebar", icon: "sidebar.left") { store.sidebar = true }
                                    .padding(.leading, 84)
                                    .transition(.opacity)
                            }
                            Spacer(minLength: 0)
                            UsageBar()
                            Spacer(minLength: 0)
                        }
                    }.frame(height: 72).padding(.horizontal, 16)
                    if case .failed(let message) = store.connection {
                        HStack {
                            Image(systemName: "wifi.exclamationmark")
                            Text(message).font(Brand.font(13))
                            Button("Reconnect") { store.start() }
                        }.padding(10).card(14).padding(.horizontal, 20)
                    }
                    if let error = store.error {
                        HStack(alignment: .center) {
                            Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                            Text(error).font(Brand.font(13)).textSelection(.enabled)
                            IconButton(label: "Dismiss error", icon: "xmark", size: 12) { store.error = nil }
                        }.padding(.horizontal, 14).padding(.vertical, 5).card(16).padding(.horizontal, 22)
                    }
                    Group {
                        switch store.route {
                        case .home: HomeView()
                        case .board: BoardView()
                        case .control: ControlCenter()
                        case .archive: ArchiveView()
                        case .session(let id): ChatView().id(id)
                        case .comparison(let id): ComparisonView(id: id).id(id)
                        }
                    }.frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .ignoresSafeArea(.container, edges: .top)
            .animation(reducedMotion ? nil : .smooth(duration: 0.28), value: store.sidebar)
        }
        .sheet(isPresented: $store.searchOpen) { SearchView() }
        .sheet(isPresented: $store.guideOpen) { GuideView() }
        .alert("Trust this folder?", isPresented: Binding(get: { store.trust != nil }, set: { _ in })) {
            Button("Cancel", role: .cancel) { store.resolveTrust(allow: false) }
            Button((store.trust?.draft.ways ?? 1) > 1 ? "Trust and start" : "Trust and send") {
                store.resolveTrust(allow: true)
            }
        } message: {
            Text(
                "\(store.trust?.cwd ?? "")\n\nProject hooks, MCP servers and settings can run code. Only continue if you trust this folder."
            )
        }
    }
}
