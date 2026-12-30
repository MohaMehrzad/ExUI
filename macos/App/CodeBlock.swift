import SwiftUI

struct EditPreview: View {
    let edit: SessionChanges.Edit
    let path: String

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            if let before = edit.before { snippet("Before", before, .red) }
            snippet("After", edit.after, Brand.weekly)
        }
    }

    @ViewBuilder private func snippet(_ label: String, _ source: String, _ color: Color) -> some View {
        HStack(spacing: 8) {
            Capsule().fill(color.opacity(0.72)).frame(width: 2).accessibilityHidden(true)
            if source.isEmpty {
                Text("\(label) · Empty").font(Brand.font(12, .medium)).foregroundStyle(Brand.muted)
                    .padding(.vertical, 6).frame(maxWidth: .infinity, alignment: .leading)
            } else {
                CodeBlock(
                    text: source, language: CodeSyntax.language(forFile: path), title: label, previewLines: 12)
            }
        }
    }
}

struct CodeBlock: View {
    let text: String
    let language: String
    var title: String?
    var previewLines = 28
    var partial = false
    var preferences: Binding<ReplyReading.Options>?

    @AppStorage("codeSize") private var preferredSize = 13
    private var codeSize: Int { min(19, max(11, preferredSize)) }
    @AppStorage("compact") private var compact = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(ReplyReading.self) private var reading: ReplyReading?
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast
    @State private var local = ReplyReading.Options()
    @State private var showingFullText = false
    @State private var findRequest = 0
    @State private var copied = false
    @State private var availableWidth = 680

    private var label: String {
        if let title { return title }
        switch language.lowercased() {
        case "sh", "shell", "bash": return "Shell"
        case "js", "javascript": return "JavaScript"
        case "ts", "typescript": return "TypeScript"
        case "py", "python": return "Python"
        case "rs", "rust": return "Rust"
        case "json", "sql", "html", "css", "yaml", "jsx", "tsx": return language.uppercased()
        default: return String(language.prefix(1)).uppercased() + language.dropFirst()
        }
    }

    private var symbol: String {
        switch language.lowercased() {
        case "shell", "sh", "bash", "zsh": "terminal"
        case "swift": "swift"
        case "json": "curlybraces"
        case "text": "text.alignleft"
        case "diff", "patch": "plus.forwardslash.minus"
        default: "chevron.left.forwardslash.chevron.right"
        }
    }

    var body: some View {
        let options = preferences ?? $local
        let wrap = options.wrappedValue.wrap
        let expanded = options.wrappedValue.expanded
        let columns = max(12, Int(Double(availableWidth - 68) / (Double(max(1, codeSize)) * 0.62)))
        let excerpt = CodeExcerpt(text, lines: previewLines, wrapColumns: wrap ? columns : nil)
        let value = expanded && !excerpt.needsViewer ? text : excerpt.preview
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: symbol).font(.system(size: 13, weight: .medium)).accessibilityHidden(true)
                Text(label).font(Brand.font(12, .semibold)).lineLimit(1)
                Spacer(minLength: 4)
                if !excerpt.needsViewer && (excerpt.lineCount >= 3 || excerpt.expandable) {
                    Button {
                        showingFullText = true
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                            .font(.system(size: 12, weight: .medium)).frame(width: 28, height: 26)
                    }
                    .accessibilityLabel("Open code viewer").accessibilityIdentifier("openCodeViewer")
                    .help("Open code viewer")
                }
                Button {
                    options.wrappedValue.wrap.toggle()
                } label: {
                    Label("Wrap", systemImage: "return").font(Brand.font(12, .medium))
                        .foregroundStyle(wrap ? Color.primary : Brand.muted)
                        .frame(width: 72, height: 26)
                        .background(.primary.opacity(wrap ? 0.065 : 0), in: Capsule())
                }
                .accessibilityLabel(wrap ? "Turn off line wrapping" : "Wrap lines")
                .accessibilityIdentifier("toggleCodeWrap")
                .help(wrap ? "Turn off line wrapping" : "Wrap lines")
                Divider().frame(height: 13)
                copyButton
            }
            .buttonStyle(ActionStyle()).foregroundStyle(Brand.muted)
            .padding(.leading, 15).padding(.trailing, 6).padding(.vertical, compact ? 3 : 6)
            .background(.primary.opacity(0.035))
            Divider().opacity(0.6)
            let code = CodeText(
                text: value, language: language, size: codeSize, compact: compact,
                wrap: wrap,
                numbered: !["text", "diff", "patch"].contains(language.lowercased())
                    && excerpt.lineCount >= 3)
            Group {
                if wrap {
                    code
                } else {
                    ScrollView(.horizontal) { code }.scrollBounceBehavior(.basedOnSize)
                }
            }
            .padding(.horizontal, compact ? 10 : 15).padding(.vertical, compact ? 9 : 14)
            if excerpt.expandable {
                Divider().opacity(0.6)
                Button {
                    if excerpt.needsViewer {
                        showingFullText = true
                    } else {
                        revealInPlace(reduceMotion: reduceMotion, reading: reading) {
                            options.wrappedValue.expanded.toggle()
                        }
                    }
                } label: {
                    Label(
                        excerpt.needsViewer
                            ? (partial ? "Open preview" : "Open full text")
                            : expanded
                                ? "Show less"
                                : excerpt.lineCount > previewLines
                                    ? "Show all \(excerpt.lineCount) lines" : "Show full text",
                        systemImage: excerpt.needsViewer
                            ? "arrow.up.left.and.arrow.down.right"
                            : expanded ? "chevron.up" : "chevron.down"
                    )
                    .font(Brand.font(12, .medium)).padding(.horizontal, 10).frame(height: 28)
                }.buttonStyle(ActionStyle()).foregroundStyle(Brand.muted).padding(4)
                    .accessibilityIdentifier("expandCode")
            }
        }
        .background(
            scheme == .dark
                ? Color(red: 0.068, green: 0.082, blue: 0.111) : Color(red: 0.974, green: 0.979, blue: 0.987)
        )
        .clipShape(shape)
        .onGeometryChange(for: Int.self) {
            Int(min(100_000, max(1, $0.size.width)))
        } action: {
            availableWidth = $0
        }
        .overlay(
            shape.strokeBorder(.primary.opacity(contrast == .increased ? 0.45 : 0.12)).allowsHitTesting(false)
        )
        .sheet(isPresented: $showingFullText) {
            let display = NSScreen.main?.visibleFrame.size ?? CGSize(width: 1080, height: 800)
            let width = min(1180, max(860, CGFloat(availableWidth) + 240))
            VStack(spacing: 12) {
                HStack {
                    Text(partial ? "\(label) · Preview" : label).font(Brand.font(15, .semibold)).lineLimit(1)
                    Spacer()
                    Button("Find", systemImage: "magnifyingglass") { findRequest += 1 }
                        .keyboardShortcut("f").accessibilityIdentifier("findCode")
                    copyButton.buttonStyle(ActionStyle())
                    Button("Done") { showingFullText = false }.keyboardShortcut(.cancelAction)
                }
                FullCodeText(text: text, language: language, size: codeSize, findRequest: findRequest)
                    .clipShape(.rect(cornerRadius: 10))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10).strokeBorder(.primary.opacity(0.12)).allowsHitTesting(
                            false))
            }.padding(18)
                .frame(
                    minWidth: min(width, max(480, display.width - 80)),
                    minHeight: min(680, max(320, display.height - 120)))
        }
        .onChange(of: text) { copied = false }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.6))
            if !Task.isCancelled { copied = false }
        }
    }

    private var copyButton: some View {
        Button {
            let board = pasteboard
            board.clearContents()
            copied = board.setString(text, forType: .string)
        } label: {
            Label(
                copied ? "Copied" : (partial ? "Copy preview" : "Copy"),
                systemImage: copied ? "checkmark" : "doc.on.doc"
            )
            .font(Brand.font(12, .medium)).frame(width: partial ? 118 : 79, height: 26)
            .contentTransition(.opacity)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: copied)
        }
        .accessibilityIdentifier("copyCode")
        .help(partial ? "Copy preview" : "Copy entire block")
    }

    private var pasteboard: NSPasteboard {
        #if DEBUG
            if Bundle.main.bundleIdentifier == "local.exui.native.uitest" {
                guard let name = ProcessInfo.processInfo.environment["EXUI_TEST_PASTEBOARD"] else {
                    return .withUniqueName()
                }
                return NSPasteboard(name: .init(name))
            }
        #endif
        return .general
    }
}

/// The native find bar searches the entire available text, independent of inline folding.
private struct FullCodeText: NSViewRepresentable {
    let text: String
    let language: String
    let size: Int
    let findRequest: Int

    @MainActor final class Coordinator {
        var style: CodeText.Style?
        var lastSearch: Int
        init(_ request: Int) { lastSearch = request }
    }

    func makeCoordinator() -> Coordinator { Coordinator(findRequest) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        if let view = scroll.documentView as? NSTextView {
            view.isEditable = false
            view.isSelectable = true
            view.isRichText = false
            view.isAutomaticLinkDetectionEnabled = false
            view.usesFindBar = true
            view.isIncrementalSearchingEnabled = true
            view.setAccessibilityIdentifier("fullCodeText")
            view.textContainerInset = NSSize(width: 12, height: 12)
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? NSTextView else { return }
        let coordinator = context.coordinator
        let style = CodeText.Style(
            language: language, size: size, compact: false,
            dark: context.environment.colorScheme == .dark,
            increasedContrast: context.environment.colorSchemeContrast == .increased,
            numbered: false)
        if style != coordinator.style || view.string != text {
            view.textStorage?.setAttributedString(style.attributed(text))
            coordinator.style = style
        }
        if coordinator.lastSearch != findRequest {
            coordinator.lastSearch = findRequest
            let find = NSMenuItem()
            find.tag = NSTextFinder.Action.showFindInterface.rawValue
            view.window?.makeFirstResponder(view)
            view.performTextFinderAction(find)
        }
    }
}
