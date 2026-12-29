import SwiftUI

enum CodeWidth: String, CaseIterable, Identifiable {
    case likeText = "Like text"
    case wider = "Wider"
    case full = "Full width"
    var id: Self { self }
    var width: CGFloat {
        switch self {
        case .likeText: 820
        case .wider: 1060
        case .full: .infinity
        }
    }
}

struct AppearancePanel: View {
    @AppStorage("theme") private var theme = Theme.system
    @AppStorage("surface") private var surface = Surface.automatic
    @AppStorage("codeSize") private var codeSize = 13
    @AppStorage("codeWidth") private var width = CodeWidth.wider
    @AppStorage("compact") private var compact = false
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        Group {
            Text("Theme and surfaces").font(Brand.font(18, .semibold)).padding(.top, 14)
            VStack(alignment: .leading, spacing: 16) {
                row("Theme") {
                    Picker("Theme", selection: $theme) {
                        ForEach(Theme.allCases) { Text($0.rawValue).tag($0) }
                    }
                }
                Divider()
                row(
                    "Liquid Glass",
                    note:
                        "Auto uses regular glass. Liquid is clearer, Frosted adds blur and Solid turns off transparency."
                ) {
                    Picker("Liquid Glass", selection: $surface) {
                        ForEach(Surface.allCases) { Text($0.rawValue).tag($0) }
                    }
                }
                if reduceTransparency || contrast == .increased {
                    Label("Your Mac’s accessibility settings keep panels solid.", systemImage: "accessibility")
                        .foregroundStyle(Brand.muted)
                }
            }.padding(20).card()
            Text("Reading code").font(Brand.font(18, .semibold)).padding(.top, 14)
            Text("For code, diffs and tool output.").font(Brand.font(13)).foregroundStyle(Brand.muted)
            VStack(alignment: .leading, spacing: 15) {
                row("Code size") {
                    Picker("Code size", selection: $codeSize) {
                        Text("Small").tag(11)
                        Text("Medium").tag(13)
                        Text("Large").tag(16)
                        Text("Extra large").tag(19)
                    }
                }
                Divider()
                row("Code width", note: "Give code blocks more room while keeping messages easy to read.") {
                    Picker("Code width", selection: $width) {
                        ForEach(CodeWidth.allCases) { Text($0.rawValue).tag($0) }
                    }
                }
                Divider()
                row("Spacing", note: "Compact fits more of the conversation on screen.") {
                    Picker("Spacing", selection: $compact) {
                        Text("Comfortable").tag(false)
                        Text("Compact").tag(true)
                    }
                }
                Divider()
                CodeBlock(
                    text: """
                        export function total(items: { price: number, qty: number }[]) {
                          return items.reduce((sum, item) => sum + item.price * item.qty, 0)
                        }
                        """, language: "typescript")
            }.padding(20).card()
        }
    }

    private func row<Content: View>(
        _ title: String, note: String? = nil,
        @ViewBuilder control: () -> Content
    ) -> some View {
        let label = VStack(alignment: .leading, spacing: 5) {
            Text(title).fontWeight(.semibold)
            if let note { Text(note).font(Brand.font(13)).lineSpacing(3).foregroundStyle(Brand.muted) }
        }.fixedSize(horizontal: false, vertical: true)
        let picker = control().labelsHidden().pickerStyle(.segmented).controlSize(.large)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 24) {
                label.frame(minWidth: 175, idealWidth: 255, maxWidth: .infinity, alignment: .leading)
                picker.fixedSize()
            }
            VStack(alignment: .leading, spacing: 10) {
                label
                picker
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct CodeBlock: View {
    @AppStorage("codeSize") private var codeSize = 13
    @AppStorage("compact") private var compact = false
    @State private var copied = false
    let text, language: String
    var body: some View {
        VStack(spacing: compact ? 5 : 9) {
            HStack {
                Text(language).font(.custom("GeistMono-Regular", size: 12)).foregroundStyle(.secondary)
                Spacer()
                Button {
                    NSPasteboard.general.clearContents()
                    copied = NSPasteboard.general.setString(text, forType: .string)
                } label: {
                    Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                }.buttonStyle(.borderless)
            }
            Divider()
            ScrollView(.horizontal) {
                Text(verbatim: text).font(.custom("GeistMono-Regular", size: CGFloat(codeSize)))
                    .textSelection(.enabled).lineSpacing(compact ? 1 : 4)
            }
        }.padding(compact ? 9 : 14).card(14)
            .task(id: copied) {
                guard copied else { return }
                try? await Task.sleep(for: .seconds(2))
                if !Task.isCancelled { copied = false }
            }
    }
}
