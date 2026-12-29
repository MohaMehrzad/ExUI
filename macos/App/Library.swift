import SwiftUI

struct SessionResult: View {
    let session: Session
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 9) {
                Image(systemName: session.active ? "waveform" : "bubble.left").frame(width: 18)
                Text(session.name).lineLimit(1)
                Spacer()
                Text(session.folder).lineLimit(1).font(Brand.font(12)).foregroundStyle(Brand.muted)
                Image(systemName: "arrow.up.right").font(.caption).foregroundStyle(Brand.muted)
            }.padding(.horizontal, 12).frame(minHeight: 36)
        }.buttonStyle(ActionStyle()).help(session.cwd ?? session.name)
    }
}

struct SearchView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var results = [Session]()
    @State private var loading = false
    @State private var problem: String?
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 12) {
            HStack(spacing: 12) {
                Image(systemName: "magnifyingglass")
                TextField("Search conversations and folders", text: $text)
                    .textFieldStyle(.plain).font(Brand.font(17)).focused($focused)
                    .onSubmit { if let item = results.first, !loading { store.navigate(.session(item.id)) } }
                if loading { ProgressView().controlSize(.small) }
                IconButton(label: "Close search", icon: "xmark") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Divider()
            if let problem {
                ContentUnavailableView(
                    "Search unavailable", systemImage: "exclamationmark.circle", description: Text(problem))
            } else if results.isEmpty && !loading {
                ContentUnavailableView(
                    text.isEmpty ? "No recent sessions" : "No matching sessions", systemImage: "magnifyingglass")
            } else {
                ScrollView {
                    LazyVStack(spacing: 2) {
                        ForEach(results) { session in
                            SessionResult(session: session) { store.navigate(.session(session.id)) }
                        }
                    }
                }
            }
        }.padding(20).frame(width: 590, height: 410)
            .onAppear { focused = true }
            .task(id: text) {
                let query = text.trimmingCharacters(in: .whitespacesAndNewlines)
                problem = nil
                results = []
                loading = true
                defer { if !Task.isCancelled { loading = false } }
                guard !query.isEmpty else {
                    results = Array(store.sessions.prefix(15))
                    return
                }
                do {
                    try await Task.sleep(for: .milliseconds(200))
                    let matches = try await store.backend.sessions(search: query)
                    if !Task.isCancelled { results = matches }
                } catch { if !Task.isCancelled { problem = error.localizedDescription } }
            }
    }
}

struct BoardView: View {
    @Environment(WorkspaceStore.self) private var store
    private static let contents: [BoardLane: (String, String)] = [
        .needs: ("questionmark.bubble", "Nothing is waiting for an answer."),
        .working: ("waveform.path.ecg", "Codex isn’t working on anything right now."),
        .terminal: ("terminal", "No sessions running in a terminal."),
        .recent: ("checkmark", "Nothing from the last two days."),
    ]

    var body: some View {
        GeometryReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text("Board").font(Brand.font(14, .semibold)).padding(.bottom, 48)
                    Text("Session board").brandHeading(36)
                    Text("Open a session to check its progress.").foregroundStyle(Brand.muted).padding(.top, 12)
                    let count = proxy.size.width >= 1000 ? 4 : 2
                    LazyVGrid(
                        columns: Array(
                            repeating: GridItem(.flexible(), spacing: 16, alignment: .top), count: count),
                        alignment: .leading, spacing: 16
                    ) {
                        ForEach(BoardLane.allCases) { lane in column(lane) }
                    }.padding(.top, 38)
                }.padding(.horizontal, 28).padding(.vertical, 14)
            }
        }
    }

    private func column(_ lane: BoardLane) -> some View {
        let cards = lane.sessions(store.sessions, now: Date())
        let info = Self.contents[lane]
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Image(systemName: info?.0 ?? "circle").frame(width: 32, height: 32)
                    .background(.primary.opacity(0.05), in: Circle())
                Text(lane.rawValue).font(Brand.font(15, .semibold))
                Spacer()
                if !cards.isEmpty {
                    Text("\(cards.count)").font(.caption).padding(5).background(
                        .primary.opacity(0.06), in: Capsule())
                }
            }
            if cards.isEmpty {
                Text(info?.1 ?? "").font(Brand.font(13)).foregroundStyle(Brand.muted)
                    .lineSpacing(4).fixedSize(horizontal: false, vertical: true).padding(.horizontal, 2)
            }
            ForEach(cards) { row in
                Button {
                    store.navigate(.session(row.id))
                } label: {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack(alignment: .firstTextBaseline) {
                            Text(row.name).font(Brand.font(14, .semibold)).lineLimit(3).multilineTextAlignment(
                                .leading)
                            Spacer()
                            Image(systemName: "arrow.up.right").font(.caption)
                        }
                        HStack {
                            Label(row.folder, systemImage: "folder").lineLimit(1).truncationMode(.middle)
                            Spacer()
                            if let date = row.updated { Text(date, style: .relative).lineLimit(1) }
                        }.font(Brand.font(11)).foregroundStyle(Brand.muted)
                    }.padding(14).card(16)
                }.buttonStyle(ActionStyle()).help(row.cwd ?? row.name)
            }
        }.padding(15).frame(maxWidth: .infinity, minHeight: 138, alignment: .topLeading).card(24)
    }
}

struct ArchiveView: View {
    @Environment(WorkspaceStore.self) private var store
    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("Archived sessions").brandHeading()
            if store.listing {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if store.archived.isEmpty {
                ContentUnavailableView("No archived sessions", systemImage: "archivebox")
            } else {
                ScrollView {
                    LazyVStack(spacing: 5) {
                        ForEach(store.archived) { item in
                            HStack {
                                SessionResult(session: item) { store.navigate(.session(item.id)) }
                                Button("Restore") {
                                    store.perform {
                                        try await $0.patch(item.id, changes: ["archived": .bool(false)])
                                    }
                                }.disabled(store.acting || !store.online || !store.can("chat"))
                            }
                        }
                    }
                }
            }
        }.padding(32)
    }
}
