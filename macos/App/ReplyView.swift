import SwiftUI

/// Retain only controls the reader changed, scoped to this conversation.
@MainActor @Observable final class ReplyReading {
    struct Options {
        var wrap = true
        var expanded = false
    }
    private var live: [Int: Options] = [:]
    private var saved: [Transcript.ID: [Int: Options]] = [:]
    var following = true
    @ObservationIgnored var atBottom = true
    @ObservationIgnored private var inspections = 0

    /// New output must not drag a disclosure away from the person reading it.
    /// Stay attached if the expanded detail still fits in the viewport.
    func holdPosition(in transaction: inout Transaction) {
        inspections += 1
        following = false
        transaction.addAnimationCompletion(criteria: .removed) { [weak self] in
            guard let self else { return }
            inspections -= 1
            if inspections == 0 && atBottom { following = true }
        }
    }

    func finish(message: Transcript.ID?) {
        guard !live.isEmpty else { return }
        if let message { saved[message] = live }
        live = [:]
    }

    func options(message: Transcript.ID?, block: Int) -> Binding<Options> {
        Binding {
            if let message { return self.saved[message]?[block] ?? Options() }
            return self.live[block] ?? Options()
        } set: { value in
            if let message { self.saved[message, default: [:]][block] = value } else { self.live[block] = value }
        }
    }
}

/// Coalesce bursty deltas, keeping one outstanding parse and the most recent text.
/// Completed messages use the same block renderer without a loading frame.
struct StreamingReply: View {
    let source: String
    @State private var pending: String?
    @State private var blocks: [ReplyBlock]?

    var body: some View {
        Group {
            if let blocks {
                ReplyContent(blocks: blocks).equatable()
            } else {
                Color.clear.frame(height: 20)
            }
        }
        .onChange(of: source, initial: true) { _, text in pending = text }
        .task(id: pending != nil) {
            while let text = pending, !Task.isCancelled {
                let rendered = await Self.parse(text)
                guard !Task.isCancelled else { return }
                blocks = rendered
                do { try await Task.sleep(for: .milliseconds(48)) } catch { return }
                if pending == text { pending = nil }
            }
        }
    }

    @concurrent private static func parse(_ source: String) async -> [ReplyBlock] {
        ReplyBlock.parse(source)
    }
}

struct ReplyView: View, Equatable {
    let source: String
    let message: Transcript.ID
    var body: some View { ReplyContent(blocks: ReplyBlock.parse(source), message: message) }
}

private struct ReplyContent: View, Equatable {
    let blocks: [ReplyBlock]
    var message: Transcript.ID?
    @Environment(ReplyReading.self) private var reading
    @AppStorage("compact") private var compact = false
    @Environment(\.colorScheme) private var scheme
    @AppStorage("codeSize") private var codeSize = 13
    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.message == rhs.message && lhs.blocks == rhs.blocks
    }

    var body: some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 10) {
            ForEach(blocks.indices, id: \.self) { index in
                switch blocks[index] {
                case .prose(let text, let style):
                    prose(text, style: style).padding(
                        .top, style.heading != nil && index > 0 ? (compact ? 4 : 9) : 0)
                case .code(let language, let code):
                    CodeBlock(
                        text: code, language: language,
                        preferences: reading.options(message: message, block: index)
                    )
                    .padding(.vertical, compact ? 0 : 4)
                case .table(let rows): table(rows)
                case .rule: Divider().messageColumn()
                }
            }
        }
    }

    private func inline(_ text: AttributedString) -> AttributedString {
        var styled = text
        for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
            styled[run.range].font = .custom("GeistMono-Regular", size: CGFloat(codeSize))
            styled[run.range].foregroundColor =
                scheme == .dark
                ? Color(red: 0.61, green: 0.82, blue: 1) : Color(red: 0.06, green: 0.31, blue: 0.62)
            styled[run.range].backgroundColor = Color.accentColor.opacity(0.09)
        }
        return styled
    }

    private func prose(_ content: AttributedString, style: ReplyBlock.Style) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            if style.quoted {
                RoundedRectangle(cornerRadius: 2).fill(.tint).frame(width: 3).accessibilityHidden(true)
            }
            if let marker = style.marker {
                Text(marker).font(Brand.font(14, .semibold)).foregroundStyle(Brand.muted)
                    .frame(minWidth: 12, alignment: .trailing)
            }
            Text(inline(content)).font(font(style.heading)).lineSpacing(style.heading == nil ? 4 : 2)
                .textSelection(.enabled)
                .accessibilityAddTraits(style.heading != nil ? [.isHeader] : [])
        }
        .foregroundStyle(style.quoted ? Brand.muted : Color.primary)
        .padding(.leading, CGFloat(min(6, max(0, style.depth - (style.marker == nil ? 0 : 1)))) * 18)
        .fixedSize(horizontal: false, vertical: true)
        .messageColumn()
    }

    private func font(_ heading: Int?) -> Font {
        switch heading {
        case 1: Brand.font(23, .bold)
        case 2: Brand.font(20, .bold)
        case 3: Brand.font(18, .semibold)
        case .some: Brand.font(16, .semibold)
        case nil: Brand.font(15)
        }
    }

    private func table(_ rows: [[AttributedString]]) -> some View {
        ScrollView(.horizontal) {
            Grid(alignment: .topLeading, horizontalSpacing: 22, verticalSpacing: 9) {
                ForEach(rows.indices, id: \.self) { i in
                    if i > 0 { Divider().gridCellUnsizedAxes(.horizontal) }
                    GridRow {
                        ForEach(rows[i].indices, id: \.self) { j in
                            Text(inline(rows[i][j])).font(Brand.font(14, i == 0 ? .semibold : .regular))
                                .accessibilityAddTraits(i == 0 ? [.isHeader] : [])
                                .frame(maxWidth: 340, alignment: .leading)
                                .fixedSize(horizontal: false, vertical: true)
                                .textSelection(.enabled)
                        }
                    }
                }
            }
            .padding(14)
        }
        .scrollBounceBehavior(.basedOnSize).card(14)
    }
}
