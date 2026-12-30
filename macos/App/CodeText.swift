import SwiftUI

/// One native selection across the whole block. Line numbers live outside text storage.
struct CodeText: NSViewRepresentable {
    let text: String
    let language: String
    let size: Int
    let compact: Bool
    let wrap: Bool
    let numbered: Bool

    struct Style: Equatable {
        let language: String
        let size: Int
        let compact: Bool
        let dark: Bool
        let increasedContrast: Bool
        let numbered: Bool

        var font: NSFont {
            NSFont(name: "GeistMono-Regular", size: CGFloat(size))
                ?? .monospacedSystemFont(ofSize: CGFloat(size), weight: .regular)
        }

        func color(_ token: CodeSyntax.Token?) -> NSColor {
            let hex: Int =
                switch token {
                case .keyword: dark ? 0xD4ACFF : 0x7835AE
                case .type: dark ? 0x74DFD4 : 0x006760
                case .function: dark ? 0x8BC5FF : 0x11549F
                case .number, .literal: dark ? 0xFFC588 : 0x95420C
                case .key: dark ? 0x99C5FF : 0x154F9A
                case .string, .addition: dark ? 0xA2E6A3 : 0x206835
                case .deletion: dark ? 0xFF9B9A : 0xA4222A
                case .comment:
                    increasedContrast ? (dark ? 0xCDD3DD : 0x394357) : (dark ? 0x98A6B9 : 0x59667A)
                case nil: dark ? 0xE0E7F0 : 0x202639
                }
            return NSColor(
                srgbRed: CGFloat(hex >> 16) / 255, green: CGFloat(hex >> 8 & 255) / 255,
                blue: CGFloat(hex & 255) / 255, alpha: 1)
        }

        func attributed(_ text: String) -> NSAttributedString {
            let paragraph = NSMutableParagraphStyle()
            paragraph.lineSpacing = compact ? 2 : 4
            paragraph.tabStops = []
            paragraph.defaultTabInterval = ("    " as NSString).size(withAttributes: [.font: font]).width
            paragraph.lineBreakMode = .byWordWrapping
            let value = NSMutableAttributedString(
                string: text,
                attributes: [
                    .font: font, .foregroundColor: color(nil), .paragraphStyle: paragraph, .ligature: 0,
                ])
            value.beginEditing()
            for span in CodeSyntax.spans(text, language: language) {
                value.addAttribute(.foregroundColor, value: color(span.token), range: span.range)
            }
            value.endEditing()
            return value
        }
    }

    final class SourceView: NSView {
        let editor = NSTextView(usingTextLayoutManager: false)
        // SwiftUI probes multiple widths and can finish with a rejected proposal.
        // Share the text storage, never the visible view's layout, with those probes.
        let measurementLayout = NSLayoutManager()
        let measurementContainer = NSTextContainer(size: .zero)
        fileprivate var gutter: CGFloat = 0
        private var lineStarts: [Int] = []
        private var numberStyle: [NSAttributedString.Key: Any] = [:]
        override var isFlipped: Bool { true }

        override func layout() {
            super.layout()
            let frame = NSRect(x: gutter, y: 0, width: max(1, bounds.width - gutter), height: bounds.height)
            if editor.frame != frame {
                editor.frame = frame
                needsDisplay = true
            }
        }

        fileprivate func setGutter(_ numbered: Bool, font: NSFont, color: NSColor) {
            lineStarts.removeAll(keepingCapacity: true)
            if numbered {
                let value = editor.string as NSString
                var start = 0
                while start < value.length {
                    lineStarts.append(start)
                    start = NSMaxRange(value.lineRange(for: NSRange(location: start, length: 0)))
                }
            }
            numberStyle = [.font: font, .foregroundColor: color]
            let digits = String(max(10, lineStarts.count)) as NSString
            gutter = numbered ? ceil(digits.size(withAttributes: numberStyle).width) + 18 : 0
            needsLayout = true
            needsDisplay = true
        }

        override func draw(_ dirtyRect: NSRect) {
            guard gutter > 0, let manager = editor.layoutManager else { return }
            for (index, start) in lineStarts.enumerated() {
                let glyph = manager.glyphIndexForCharacter(at: start)
                let used = manager.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil)
                if used.maxY < dirtyRect.minY { continue }
                if used.minY > dirtyRect.maxY { break }
                let label = String(index + 1) as NSString
                let x = gutter - 18 - label.size(withAttributes: numberStyle).width
                label.draw(at: NSPoint(x: x, y: used.minY), withAttributes: numberStyle)
            }
        }
    }

    @MainActor final class Coordinator {
        fileprivate var content: String?
        private var style: Style?

        fileprivate func update(_ source: CodeText, context: Context, in view: SourceView) {
            let next = Style(
                language: source.language, size: source.size, compact: source.compact,
                dark: context.environment.colorScheme == .dark,
                increasedContrast: context.environment.colorSchemeContrast == .increased,
                numbered: source.numbered)
            guard next != style || content != source.text else { return }
            let selection = view.editor.selectedRange()
            view.editor.textStorage?.setAttributedString(next.attributed(source.text))
            view.setGutter(next.numbered, font: next.font, color: next.color(.comment))
            if NSMaxRange(selection) <= source.text.utf16.count { view.editor.setSelectedRange(selection) }
            content = source.text
            style = next
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> SourceView {
        let source = SourceView()
        let view = source.editor
        source.addSubview(view)
        source.measurementContainer.lineFragmentPadding = 0
        source.measurementLayout.addTextContainer(source.measurementContainer)
        view.textStorage?.addLayoutManager(source.measurementLayout)
        view.textContainer?.lineFragmentPadding = 0
        view.textContainer?.widthTracksTextView = true
        view.textContainer?.heightTracksTextView = false
        view.textContainer?.size = CGSize(width: 1, height: CGFloat.greatestFiniteMagnitude)
        view.drawsBackground = false
        view.isEditable = false
        view.isSelectable = true
        view.isRichText = false
        view.isHorizontallyResizable = false
        view.isVerticallyResizable = false
        view.textContainerInset = .zero
        view.isAutomaticLinkDetectionEnabled = false
        view.setAccessibilityLabel("Code")
        view.setAccessibilityIdentifier("codeSource")
        return source
    }

    func updateNSView(_ view: SourceView, context: Context) {
        context.coordinator.update(self, context: context, in: view)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView view: SourceView, context: Context) -> CGSize? {
        let container = view.measurementContainer
        let layout = view.measurementLayout
        let width = wrap ? max(1, (proposal.width ?? 820) - view.gutter) : CGFloat.greatestFiniteMagnitude
        if container.size.width != width {
            container.size = CGSize(width: width, height: CGFloat.greatestFiniteMagnitude)
        }
        layout.ensureLayout(for: container)
        let rect = layout.usedRect(for: container)
        return CGSize(
            width: wrap ? width + view.gutter : ceil(rect.width) + view.gutter + 1,
            height: max(CGFloat(size + 3), ceil(rect.height)))
    }
}
