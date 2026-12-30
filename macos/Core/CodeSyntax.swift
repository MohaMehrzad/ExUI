import Foundation

/// The preview is bounded independently of the original string used for copy and full view.
struct CodeExcerpt: Equatable, Sendable {
    let preview: String
    let expandable: Bool
    let needsViewer: Bool
    let lineCount: Int

    init(_ source: String, lines: Int, wrapColumns: Int? = nil) {
        let large = source.utf8.count > 32_768
        let budget = max(1, lines)
        var rows = 1
        var visualLines = 1
        var column = 0
        var cut: String.Index?
        var index = source.startIndex
        while index < source.endIndex {
            let character = source[index]
            let next = source.index(after: index)
            if character.isNewline {
                rows += 1
                visualLines += 1
                column = 0
            } else if let wrapColumns {
                let width = character == "\t" ? 4 : (character.isASCII ? 1 : 2)
                if column + width > max(1, wrapColumns) {
                    visualLines += 1
                    column = 0
                }
                column += width
            }
            if cut == nil
                && (visualLines > budget || source.utf8.distance(from: source.startIndex, to: next) > 8_192)
            {
                cut = index
            }
            // Avoid scanning an entire log just to label a preview.
            if cut != nil && (large || rows > 300) { break }
            index = next
        }
        lineCount = rows
        needsViewer = large || rows > 300
        expandable = cut != nil
        preview = cut.map { String(source[..<$0]) } ?? source
    }
}

/// Lexical color only. The source stays verbatim and is never evaluated or interpreted as markup.
enum CodeSyntax {
    enum Token: Sendable {
        case comment, keyword, literal, number, string, type, function, key, addition, deletion
    }
    struct Span: Equatable, Sendable {
        let range: NSRange
        let token: Token
    }
    private enum Mode { case regular, rust, script, python, shell, json, sql, yaml, diff, plain }

    static func language(forFile path: String?) -> String {
        guard let path else { return "text" }
        let suffix = (path as NSString).pathExtension.lowercased()
        switch suffix {
        case "m", "mm": return "objc"
        case "h", "hpp", "cc", "cxx": return "cpp"
        default: return mode(suffix) == .plain ? "text" : suffix
        }
    }

    private static func mode(_ language: String) -> Mode {
        switch language.lowercased() {
        case "swift", "c", "cpp", "c++", "csharp", "cs", "java", "go", "kotlin", "kt", "dart", "scala",
            "javascript", "js", "jsx", "ts", "tsx", "typescript", "objc", "objective-c", "css", "scss", "php":
            .regular
        case "rust", "rs": .rust
        case "json", "jsonc": .json
        case "python", "py": .python
        case "ruby", "rb", "r", "toml": .script
        case "sh", "shell", "bash", "zsh", "console", "fish", "powershell": .shell
        case "sql": .sql
        case "yaml", "yml": .yaml
        case "diff", "patch": .diff
        default: .plain
        }
    }

    private static let keywords: Set<String> = [
        "actor", "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
        "def", "default", "defer", "do", "dyn", "else", "elif", "end", "enum", "except", "export",
        "extends", "extension", "false", "fileprivate", "final", "finally", "fn", "for", "from", "func",
        "function", "get", "go", "guard", "if", "impl", "import", "in", "init", "inline", "interface",
        "internal", "is", "lambda", "let", "match", "mod", "mut", "new", "nonisolated", "of", "open",
        "override", "package", "pass", "private", "protected", "protocol", "pub", "public", "raise",
        "ref", "return", "self", "set", "some", "static", "struct", "super", "switch", "this", "throw",
        "throws", "trait", "try", "type", "typealias", "use", "val", "var", "void", "where", "while",
        "with", "yield",
    ]
    private static let sql: Set<String> = [
        "select", "from", "update", "where", "delete", "insert", "into", "values", "join", "inner", "on",
        "create", "table", "left", "right", "as", "and", "or", "not", "by", "order", "group", "limit",
        "having", "asc", "desc", "distinct", "union", "set", "case", "when", "then", "end", "else",
    ]

    static func spans(_ source: String, language: String) -> [Span] {
        let mode = mode(language)
        guard mode != .plain, source.utf8.count <= 64 * 1024 else { return [] }
        let units = Array(source.utf16)
        var i = 0
        var spans = [Span]()
        var command = true
        let slash = mode == .regular || mode == .rust || mode == .json
        let hash = [.python, .shell, .script, .yaml].contains(mode)

        func peek(_ n: Int = 0) -> UInt16 { i + n < units.count ? units[i + n] : 0 }
        func digit(_ c: UInt16) -> Bool { c >= 48 && c <= 57 }
        func letter(_ c: UInt16) -> Bool { (65...90).contains(c) || (97...122).contains(c) || c == 95 }
        func endOfLine() {
            while i < units.count, units[i] != 10 && units[i] != 13 { i += 1 }
        }
        func add(_ start: Int, _ token: Token) {
            if i > start { spans.append(Span(range: NSRange(location: start, length: i - start), token: token)) }
        }
        while i < units.count {
            let start = i
            let c = units[i]
            if c == 10 || c == 13 {
                i += 1
                command = true
            } else if mode == .diff {
                endOfLine()
                if c == 43 { add(start, .addition) }
                if c == 45 { add(start, .deletion) }
                if c == 64 { add(start, .key) }
            } else if (hash && c == 35) || (slash && c == 47 && peek(1) == 47)
                || (mode == .sql && c == 45 && peek(1) == 45)
            {
                endOfLine()
                add(start, .comment)
            } else if (slash || mode == .sql) && c == 47 && peek(1) == 42 {
                i += 2
                while i < units.count, !(peek() == 42 && peek(1) == 47) { i += 1 }
                i = min(units.count, i + 2)
                add(start, .comment)
            } else if c == 34 || c == 96 || (c == 39 && !(mode == .rust && letter(peek(1)) && peek(2) != 39)) {
                let triple = peek(1) == c && peek(2) == c && (c == 34 || mode == .python)
                i += triple ? 3 : 1
                while i < units.count {
                    if peek() == 92 {
                        i = min(units.count, i + 2)
                        continue
                    }
                    if peek() == c && (!triple || (peek(1) == c && peek(2) == c)) {
                        i += triple ? 3 : 1
                        break
                    }
                    if !triple && c != 96 && peek() == 10 { break }
                    i += 1
                }
                add(start, peek() == 58 ? .key : .string)
                command = false
            } else if digit(c) {
                i += 1
                while digit(peek()) || peek() == 95 || (peek() == 46 && digit(peek(1))) { i += 1 }
                add(start, .number)
            } else if letter(c) || (mode == .shell && (c == 45 || c == 36)) {
                i += 1
                while letter(peek()) || digit(peek()) || (mode == .shell && peek() == 45) { i += 1 }
                let word = String(decoding: units[start..<i], as: UTF16.self)
                if ["true", "false", "nil", "null", "None", "False", "True", "undefined"].contains(word) {
                    add(start, .literal)
                } else if mode == .shell {
                    if command { add(start, .function) } else if c == 45 || c == 36 { add(start, .key) }
                } else if mode == .sql {
                    if sql.contains(word.lowercased()) { add(start, .keyword) }
                } else if mode == .yaml || mode == .json {
                    if peek() == 58 { add(start, .key) }
                } else if keywords.contains(word) {
                    add(start, .keyword)
                } else if (65...90).contains(c) {
                    add(start, .type)
                } else if peek() == 40 || (mode == .rust && peek() == 33) {
                    add(start, .function)
                }
                command = false
            } else {
                if c == 124 || c == 59 || c == 38 { command = true }
                i += 1
            }
        }
        return spans
    }
}
