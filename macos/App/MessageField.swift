import SwiftUI

struct MessageField: View {
    @Environment(WorkspaceStore.self) private var store
    @FocusState.Binding var focused: Bool
    let home: Bool
    let loadingImages: Bool
    @State private var selection: TextSelection?
    @State private var results: [FileSuggestion] = []
    @State private var resolved: Mention?
    @State private var dismissed: Mention?
    @State private var selected = 0
    @State private var failure: String?

    private var mention: Mention? {
        guard focused, store.online, let path = store.folder,
            store.folders.contains(where: { $0.path == path && $0.trusted && $0.exists }),
            case .selection(let range) = selection?.indices, range.isEmpty
        else { return nil }
        return Mention(text: store.draft.text, caret: range.lowerBound, folder: path)
    }

    var body: some View {
        @Bindable var store = store
        let query = mention
        if let query, dismissed != query {
            suggestions(query)
        }
        TextField(
            home ? "Describe what you’d like to do…" : "Ask a follow-up…",
            text: $store.draft.text, selection: $selection, axis: .vertical
        )
        .textFieldStyle(.plain).font(Brand.font(home ? 16 : 15))
        .lineLimit(1...7).focused($focused)
        .frame(minHeight: home ? 58 : 37, alignment: .topLeading)
        .padding(.horizontal, 11).padding(.top, home ? 10 : 5)
        .accessibilityLabel("Message ExUI").accessibilityIdentifier("messageField")
        .onKeyPress(keys: [.return, .tab, .upArrow, .downArrow, .escape], phases: [.down, .repeat]) { key in
            guard key.modifiers.intersection([.shift, .option, .control]).isEmpty else { return .ignored }
            if key.key == .return && key.phase == .repeat { return .handled }
            if let query, query != dismissed {
                if key.key == .escape {
                    dismissed = query
                    return .handled
                }
                if resolved != query && (key.key == .return || key.key == .tab) { return .handled }
                if resolved == query && !results.isEmpty {
                    if key.key == .upArrow || key.key == .downArrow {
                        selected = (selected + (key.key == .upArrow ? -1 : 1) + results.count) % results.count
                    } else if results.indices.contains(selected) {
                        choose(results[selected], for: query)
                    }
                    return .handled
                }
            }
            if key.key == .return {
                if !loadingImages { store.submit() }
                return .handled
            }
            return .ignored
        }
        .task(id: query) {
            results = []
            resolved = nil
            selected = 0
            failure = nil
            dismissed = nil
            guard let query else { return }
            do {
                try await Task.sleep(for: .milliseconds(170))
                let files = try await store.backend.suggestions(query.query, in: query.folder)
                guard !Task.isCancelled && mention == query else { return }
                results = files
                resolved = query
            } catch {
                if !Task.isCancelled && mention == query {
                    resolved = query
                    failure = error.localizedDescription
                }
            }
        }
    }

    private func suggestions(_ query: Mention) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("Mention a file").fontWeight(.semibold)
                Spacer()
                if query != resolved { ProgressView().controlSize(.small) }
                IconButton(label: "Close file suggestions", icon: "xmark", size: 12) { dismissed = query }
            }
            if resolved == query && results.isEmpty {
                Text(failure ?? "No files found.").foregroundStyle(.secondary)
            } else if resolved == query {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(spacing: 1) {
                            ForEach(Array(results.enumerated()), id: \.element.id) { index, file in
                                Button {
                                    choose(file, for: query)
                                } label: {
                                    Label(file.path, systemImage: file.isDir ? "folder" : "doc")
                                        .lineLimit(1).truncationMode(.middle).padding(.horizontal, 9)
                                        .frame(maxWidth: .infinity, minHeight: 28, alignment: .leading)
                                }.buttonStyle(ActionStyle(selected: selected == index)).id(index)
                                    .accessibilityLabel("Mention \(file.path)")
                            }
                        }
                    }.frame(height: min(145, CGFloat(results.count) * 29))
                        .onChange(of: selected) { proxy.scrollTo(selected) }
                }
            }
        }.font(Brand.font(13)).padding(.horizontal, 10)
    }

    private func choose(_ file: FileSuggestion, for query: Mention) {
        guard store.folder == query.folder, resolved == query,
            store.draft.text == query.prefix + "@" + query.query + query.suffix
        else { return }
        do {
            let next = try query.inserting(file)
            store.draft.text = next.text
            selection = TextSelection(insertionPoint: next.caret)
            focused = true
        } catch { store.report(error) }
    }
}
