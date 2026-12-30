import Foundation

/// Parse once per visible answer using Foundation's Markdown parser. The app
/// displays inert image descriptions and never fetches remote media on render.
enum ReplyBlock: Equatable, Sendable {
    struct Style: Equatable, Sendable {
        var heading: Int?
        var marker: String?
        var depth = 0
        var quoted = false
    }

    case prose(AttributedString, Style)
    case code(language: String, source: String)
    case table([[AttributedString]])
    case rule

    static func parse(_ source: String) -> [Self] {
        guard !source.isEmpty else { return [] }
        // Prefer a selectable plain answer to losing content or allocating
        // an unbounded number of native views for large generated files.
        func plain() -> [Self] { [.prose(AttributedString(source), Style())] }
        guard source.utf8.count <= 256 * 1024,
            let document = try? AttributedString(
                markdown: source,
                options: .init(interpretedSyntax: .full, failurePolicy: .throwError))
        else { return plain() }
        var output: [Self] = []
        var table = [[AttributedString]]()
        var tableID: Int?
        var markedItems = Set<Int>()
        var cells = 0
        func closeTable() {
            if !table.isEmpty { output.append(.table(table)) }
            tableID = nil
            table = []
        }
        for (intent, range) in document.runs[\.presentationIntent] {
            guard !Task.isCancelled, output.count < 1_000 else { return plain() }
            let parts = intent?.components ?? []
            let content = clean(AttributedString(document[range]))
            if case .tableCell(let column) = parts.first?.kind,
                let section = parts.first(where: {
                    if case .table = $0.kind { return true }
                    return false
                }),
                case .table(let columns) = section.kind
            {
                if tableID != section.identity {
                    closeTable()
                    tableID = section.identity
                }
                let row =
                    parts.compactMap { part -> Int? in
                        if case .tableRow(let index) = part.kind { return index }
                        return nil
                    }.first ?? 0
                cells += 1
                guard (1...32).contains(columns.count), columns.indices.contains(column), (0...500).contains(row),
                    (row + 1) * columns.count <= 2_000, cells <= 2_000
                else { return plain() }
                while table.count <= row {
                    table.append(Array(repeating: AttributedString(), count: columns.count))
                }
                table[row][column] = content
                continue
            }
            closeTable()
            switch parts.first?.kind {
            case .thematicBreak:
                output.append(.rule)
            case .codeBlock(let language):
                var code = String(content.characters)
                if code.last == "\n" { code.removeLast() }
                output.append(
                    .code(
                        language: language?.split(whereSeparator: \.isWhitespace).first.map(String.init) ?? "Code",
                        source: code))
            default:
                var style = Style()
                var item: (id: Int, ordinal: Int)?
                for part in parts {
                    switch part.kind {
                    case .header(let level): style.heading = level
                    case .blockQuote: style.quoted = true
                    case .listItem(let n):
                        if item == nil { item = (part.identity, n) }
                        style.depth += 1
                    case .orderedList, .unorderedList:
                        if let item, style.marker == nil, markedItems.insert(item.id).inserted {
                            style.marker = part.kind == .orderedList ? "\(item.ordinal)." : "•"
                        }
                    default: break
                    }
                }
                output.append(.prose(content, style))
            }
        }
        closeTable()
        return output.isEmpty ? plain() : output
    }

    private static func clean(_ value: AttributedString) -> AttributedString {
        // Foundation turns soft Markdown breaks into spaces. Keep written lines
        // distinct, including lists of paths and streaming terminal-like replies.
        var text = AttributedString()
        var start = value.startIndex
        for (intent, range) in value.runs[\.inlinePresentationIntent] where intent?.contains(.softBreak) == true {
            text.append(value[start..<range.lowerBound])
            text.append(AttributedString("\n"))
            start = range.upperBound
        }
        if start == value.startIndex { text = value } else { text.append(value[start...]) }
        text.presentationIntent = nil
        text.imageURL = nil
        for run in text.runs {
            guard let link = run.link else { continue }
            let scheme = link.scheme?.lowercased()
            guard scheme == "http" || scheme == "https", link.host()?.isEmpty == false,
                link.user() == nil, link.password() == nil
            else {
                text[run.range].link = nil
                continue
            }
        }
        return text
    }
}
