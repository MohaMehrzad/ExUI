import SwiftUI

struct GuideView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var shortcuts = false

    var body: some View {
        VStack(alignment: .leading, spacing: 17) {
            HStack {
                Text("Getting started").brandHeading(21)
                Spacer()
                IconButton(label: "Close guide", icon: "xmark", size: 14) { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            Text("ExUI connects to Codex or Antigravity on your Mac. Each conversation is called a session.")
                .foregroundStyle(Brand.muted)
            step(
                "folder", "Choose a folder",
                "Open a new session and pick the folder on your Mac that holds your project. Only trust folders you know."
            )
            step(
                "bubble.left", "Ask in your own words",
                "Try “What does this project do?” Edit a starter prompt, attach a screenshot or type @ in a trusted folder to mention a file."
            )
            step(
                "checkmark.shield", "Choose what’s allowed",
                "Workspace lets your assistant edit project files. Choose Read-only in Options to explore without edits. Check each permission request."
            )
            Divider()
            Text(
                "Reopen a session from the sidebar. The Board shows what’s running and what needs your attention."
            )
            .foregroundStyle(Brand.muted)
            HStack {
                Button {
                    shortcuts.toggle()
                } label: {
                    Label("Keyboard shortcuts", systemImage: "keyboard")
                }.buttonStyle(.borderless)
                    .popover(isPresented: $shortcuts) {
                        VStack(alignment: .leading, spacing: 14) {
                            Text("Keyboard shortcuts").font(Brand.font(16, .semibold))
                            ForEach(Self.keys, id: \.0) { name, keys in
                                LabeledContent(name, value: keys)
                            }
                        }.padding(20).frame(width: 330)
                    }
                Spacer()
                Button("Got it") { dismiss() }.buttonStyle(.glassProminent).keyboardShortcut(.defaultAction)
                    .controlSize(.large)
            }
        }
        .font(Brand.font(14)).lineSpacing(4).fixedSize(horizontal: false, vertical: true)
        .padding(22).frame(width: 512)
    }

    private static let keys = [
        ("New session", "⌘N"), ("Search sessions", "⌘K"), ("Session board", "⇧⌘B"),
        ("Toggle sidebar", "⌃⌘S"), ("Control Center", "⌘,"), ("Refresh", "⌘R"),
        ("Send message", "Return or ⌘Return"), ("New line", "⇧Return"),
        ("Choose file suggestion", "↑ ↓ then Return"), ("Dismiss", "Esc"),
    ]

    private func step(_ icon: String, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 13) {
            Image(systemName: icon).font(.title2).foregroundStyle(.tint).frame(width: 40, height: 40)
                .background(Color.accentColor.opacity(0.095), in: RoundedRectangle(cornerRadius: 14))
            VStack(alignment: .leading, spacing: 5) {
                Text(title).font(Brand.font(15, .semibold))
                Text(detail).foregroundStyle(Brand.muted).fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}
