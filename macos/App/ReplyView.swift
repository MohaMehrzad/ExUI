import SwiftUI

/// A single stable view per completed assistant answer. A running turn streams as text.
struct ReplyView: View, Equatable {
    let source: String

    var body: some View {
        let blocks = ReplyBlock.parse(source)
        VStack(alignment: .leading, spacing: 10) {
            ForEach(blocks.indices, id: \.self) { index in
                switch blocks[index] {
                case .prose(let text, let style): prose(text, style: style)
                case .code(let language, let code): CodeBlock(text: code, language: language)
                case .table(let rows): table(rows)
                case .rule: Divider().messageColumn()
                }
            }
        }
    }

    private func prose(_ content: AttributedString, style: ReplyBlock.Style) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            if style.quoted {
                RoundedRectangle(cornerRadius: 2).fill(.tint).frame(width: 3).accessibilityHidden(true)
            }
            if let marker = style.marker { Text(marker).font(Brand.font(15, .medium)) }
            Text(content).font(font(style.heading)).lineSpacing(style.heading == nil ? 4 : 2)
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
                            Text(rows[i][j]).font(Brand.font(14, i == 0 ? .semibold : .regular))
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
