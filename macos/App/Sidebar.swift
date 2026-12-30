import SwiftUI

struct Sidebar: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var collapsed: Set<String> = []
    @State private var expanded: Set<String> = []
    @State private var pendingArchive: Session?
    @State private var renaming: Session?
    @State private var title = ""

    var body: some View {
        VStack(spacing: 3) {
            HStack(spacing: 9) {
                Brand.logo.resizable().frame(width: 27, height: 27)
                    .clipShape(RoundedRectangle(cornerRadius: 6.5)).accessibilityHidden(true)
                Text("ExUI").font(Brand.font(19, .bold)).tracking(-0.8)
                Spacer()
                IconButton(label: "Hide sidebar", icon: "sidebar.left") { store.sidebar = false }
            }.padding(.horizontal, 5).padding(.bottom, 9)
            Button {
                store.navigate(.home)
            } label: {
                HStack(spacing: 9) {
                    Image(systemName: "plus").foregroundStyle(.tint)
                    Text("New session").font(Brand.font(14, .semibold))
                }.frame(maxWidth: .infinity, minHeight: 28)
            }
            .buttonStyle(.glass).controlSize(.large).accessibilityIdentifier("newSession")
            .padding(.bottom, 10)
            sidebarButton("Search", "magnifyingglass", hint: "⌘K") { store.searchOpen = true }
            sidebarButton("Board", "square.grid.2x2", selected: store.route == .board) { store.navigate(.board) }

            HStack {
                Text("Sessions").font(Brand.font(12, .semibold)).foregroundStyle(Brand.muted)
                Spacer()
                if store.listing { ProgressView().controlSize(.small) }
            }.frame(height: 18).padding(.horizontal, 12).padding(.top, 22).padding(.bottom, 8)
            ScrollView {
                LazyVStack(spacing: 4) {
                    let active = store.sessions.filter(\.active).sorted {
                        $0.live?.state == "awaiting_input" && $1.live?.state != "awaiting_input"
                    }
                    if !active.isEmpty {
                        Text("Active").font(Brand.font(12, .medium)).foregroundStyle(Brand.muted)
                            .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 12)
                        ForEach(active) { session in
                            row(session, active: true).id("active-\(session.id)")
                        }
                    }
                    ForEach(SessionGroup.grouped(store.sessions, in: store.folders)) { group in
                        folder(group)
                    }
                    if store.sessions.isEmpty && !store.listing {
                        Text(
                            store.online
                                ? "Your sessions will appear here, grouped by folder."
                                : "Reconnect to load your sessions."
                        )
                        .font(Brand.font(13)).foregroundStyle(Brand.muted).lineSpacing(4)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(12)
                    }
                }
            }.frame(maxHeight: .infinity)
            sidebarButton("Getting started", "book") { store.guideOpen = true }
            HStack(spacing: 0) {
                sidebarButton("Control Center", "gearshape", selected: store.route == .control) {
                    store.navigate(.control)
                }
                IconButton(label: "Archived sessions", icon: "archivebox", size: 15) { store.navigate(.archive) }
                Circle().fill(store.online ? Brand.weekly : .orange).frame(width: 8, height: 8)
                    .accessibilityLabel(store.connection.label).help(store.connection.label).padding(.trailing, 6)
            }
        }
        .padding(.horizontal, 11).padding(.top, 10).padding(.bottom, 10)
        .floating(27)
        .alert(
            "Rename session", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })
        ) {
            TextField("Session name", text: $title)
            Button("Cancel", role: .cancel) { renaming = nil }
            Button("Save") {
                if let session = renaming { patch(session.id, "title", .string(title)) }
                renaming = nil
            }.disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .confirmationDialog(
            "Archive this session?",
            isPresented: Binding(
                get: { pendingArchive != nil }, set: { if !$0 { pendingArchive = nil } }),
            titleVisibility: .visible, presenting: pendingArchive
        ) { session in
            Button("Archive") { patch(session.id, "archived", .bool(true)) }
        } message: { _ in
            Text("This also archives the original conversation. You can restore it from Archived sessions.")
        }
    }

    private func sidebarButton(
        _ name: String, _ icon: String, selected: Bool = false, hint: String? = nil,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Image(systemName: icon).font(.system(size: 15)).frame(width: 17)
                Text(name).font(Brand.font(14, selected ? .semibold : .medium))
                Spacer(minLength: 0)
                if let hint {
                    Text(hint).font(.system(size: 11, weight: .medium)).padding(.horizontal, 5)
                        .padding(.vertical, 3).background(
                            .primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 5))
                }
            }.padding(.horizontal, 12).frame(minHeight: 40)
        }.buttonStyle(ActionStyle(selected: selected)).foregroundStyle(.primary.opacity(selected ? 1 : 0.8))
            .accessibilityLabel(name).accessibilityAddTraits(selected ? [.isSelected] : [])
    }

    private func folder(_ group: SessionGroup) -> some View {
        let closed = collapsed.contains(group.id)
        return VStack(spacing: 4) {
            Button {
                revealInPlace(reduceMotion: reduceMotion) {
                    if closed { collapsed.remove(group.id) } else { collapsed.insert(group.id) }
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "chevron.right").font(.system(size: 10, weight: .medium))
                        .rotationEffect(.degrees(closed ? 0 : 90))
                    Image(systemName: "folder")
                    Text(group.name).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 0)
                }.padding(.horizontal, 10).frame(minHeight: 32)
            }.buttonStyle(ActionStyle()).font(Brand.font(13, .semibold)).help(group.id)
                .accessibilityLabel(group.name)
                .accessibilityValue(closed ? "Collapsed" : "Expanded")
            if !closed {
                let more = expanded.contains(group.id)
                LazyVStack(spacing: 4) {
                    ForEach(group.sessions.prefix(more ? group.sessions.count : 4)) { row($0, active: false) }
                }
                .clipped()
                if group.sessions.count > 4 {
                    let label = more ? "Show fewer" : "Show \(group.sessions.count - 4) more"
                    Button(label) {
                        revealInPlace(reduceMotion: reduceMotion) {
                            if more { expanded.remove(group.id) } else { expanded.insert(group.id) }
                        }
                    }.buttonStyle(.link).contentTransition(.identity)
                        .font(Brand.font(12)).frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.leading, 28).padding(.vertical, 4)
                        .accessibilityLabel("\(label) in \(group.name)")
                        .accessibilityIdentifier("folderSessionLimit")
                }
            }
        }
        .clipped()
    }

    private func row(_ item: Session, active: Bool) -> some View {
        Button {
            store.navigate(.session(item.id))
        } label: {
            HStack(spacing: 6) {
                if active || item.pinned {
                    Image(
                        systemName: active
                            ? (item.external
                                ? "terminal"
                                : item.live?.state == "awaiting_input" ? "questionmark.circle.fill" : "waveform")
                            : "pin.fill"
                    )
                    .font(.system(size: 12)).foregroundStyle(active ? Color.accentColor : .secondary)
                }
                Text(item.name).font(Brand.font(13, store.route.id == item.id ? .medium : .regular))
                    .lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 0)
                if let date = item.updated {
                    Text(.currentDate, format: .offset(to: date, maxFieldCount: 1, sign: .never))
                        .font(.system(size: 11)).monospacedDigit().foregroundStyle(Brand.muted)
                        .lineLimit(1).fixedSize().help(date.formatted())
                }
            }.padding(.leading, active ? 12 : 26).padding(.trailing, 8).frame(minHeight: 32)
        }.buttonStyle(ActionStyle(selected: store.route.id == item.id)).font(Brand.font(13))
            .accessibilityLabel(item.name).accessibilityValue(item.stateLabel)
            .accessibilityAddTraits(store.route.id == item.id ? [.isSelected] : [])
            .help(item.name + "\n" + (item.cwd ?? ""))
            .contextMenu {
                Button("Open") { store.navigate(.session(item.id)) }
                Button("New session here") {
                    if let cwd = item.cwd {
                        store.chooseFolder(cwd)
                        store.navigate(.home)
                    }
                }.disabled(item.cwd == nil)
                if store.can("chat") {
                    Button(item.pinned ? "Unpin" : "Pin") { patch(item.id, "pinned", .bool(!item.pinned)) }
                    Button("Rename…") {
                        title = item.name
                        renaming = item
                    }
                    Button("Archive…") { pendingArchive = item }.disabled(item.active)
                }
            }
    }

    private func patch(_ id: String, _ key: String, _ value: JSON) {
        store.perform { try await $0.patch(id, changes: [key: value]) }
    }
}

struct UsageBar: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.colorScheme) private var scheme
    var body: some View {
        TimelineView(.periodic(from: .now, by: 15)) { context in
            let values = store.online ? store.usage?.readings(now: context.date) ?? [] : []
            HStack(spacing: 12) {
                if values.isEmpty {
                    if !store.online && store.connection != .starting {
                        Image(systemName: "wifi.exclamationmark")
                    } else if store.connection == .starting {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "gauge.with.dots.needle.50percent")
                    }
                    Text(store.online ? (store.usageIssue ?? "No usage limits reported") : store.connection.label)
                        .font(Brand.font(13, .medium))
                } else {
                    ForEach(values) { value in
                        if value.id != values.first?.id { Divider().frame(height: 27) }
                        reading(value)
                    }
                }
                IconButton(label: "Refresh usage", icon: "arrow.clockwise", size: 13) {
                    if store.online { store.refreshUsage() } else { store.reload() }
                }
            }
            .padding(.leading, 17).padding(.trailing, 9).padding(.vertical, 10).floating(28)
            .frame(maxWidth: values.isEmpty ? nil : 680)
        }
    }

    private func reading(_ reading: Usage.Reading) -> some View {
        HStack(spacing: 10) {
            ZStack {
                Circle().stroke(.primary.opacity(0.09), lineWidth: 3.3)
                Circle().trim(from: 0, to: reading.used / 100)
                    .stroke(
                        reading.id == "primary" ? Brand.gauge : Brand.weekly,
                        style: StrokeStyle(lineWidth: 3.3, lineCap: .round)
                    )
                    .rotationEffect(.degrees(-90))
            }.frame(width: 27, height: 27).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 7) {
                    Text(reading.label).fontWeight(.bold)
                    Text("\(reading.used, specifier: "%.0f")% used")
                    Text("\(100 - reading.used, specifier: "%.0f")% left").foregroundStyle(Brand.muted)
                }.font(Brand.font(12, .medium)).lineLimit(1).minimumScaleFactor(0.85)
                if let date = reading.estimatedLimit ?? reading.reset {
                    Text(
                        (reading.estimatedLimit == nil ? "Resets " : "Est. limit ")
                            + date.formatted(.dateTime.weekday().month().day().hour().minute())
                    )
                    .font(Brand.font(11)).foregroundStyle(
                        reading.estimatedLimit == nil
                            ? Brand.muted
                            : scheme == .dark ? Color.orange : Color(red: 0.57, green: 0.31, blue: 0.03)
                    )
                    .lineLimit(1).minimumScaleFactor(0.82)
                }
            }
            Spacer(minLength: 0)
        }.accessibilityElement(children: .combine)
    }
}
