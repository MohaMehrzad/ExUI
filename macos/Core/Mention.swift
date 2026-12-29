import Foundation

/// The Rust team reader accepts a whitespace-delimited @path or @ followed by a JSON string.
struct Mention: Hashable, Sendable {
    let folder, query, prefix, suffix: String

    init?(text: String, caret: String.Index, folder: String) {
        guard !folder.isEmpty, caret >= text.startIndex, caret <= text.endIndex,
            let insertion = caret.samePosition(in: text)
        else { return nil }
        let head = text[..<insertion]
        let start = head.lastIndex(where: \.isWhitespace).map { text.index(after: $0) } ?? text.startIndex
        let token = head[start...]
        guard token.first == "@", !token.dropFirst().contains("@"), !token.hasPrefix("@\"") else { return nil }
        self.folder = folder
        query = String(token.dropFirst())
        prefix = String(text[..<start])
        suffix = String(text[insertion...])
    }

    func inserting(_ item: FileSuggestion) throws -> (text: String, caret: String.Index) {
        let name: String
        if item.path.contains(where: { $0.isWhitespace || $0 == "\"" || $0 == "\\" }) {
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.withoutEscapingSlashes]
            name = String(decoding: try encoder.encode(item.path), as: UTF8.self)
        } else {
            name = item.path
        }
        let before = prefix + "@" + name + (item.isDir ? "" : " ")
        let text = before + suffix
        return (text, text.index(text.startIndex, offsetBy: before.count))
    }
}
