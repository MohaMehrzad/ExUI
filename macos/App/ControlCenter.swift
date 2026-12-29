import SwiftUI

extension ControlPane {
    fileprivate var icon: String {
        switch self {
        case .overview: "square.grid.2x2"
        case .models: "cpu"
        case .permissions: "checkmark.shield"
        case .memory: "brain"
        case .mcp: "powerplug"
        case .plugins: "puzzlepiece.extension"
        case .agents: "person.3"
        case .skills: "wand.and.stars"
        case .hooks: "link"
        case .usage: "gauge.with.dots.needle.50percent"
        case .background: "square.3.layers.3d"
        case .account: "person"
        case .devices: "desktopcomputer"
        case .appearance: "paintpalette"
        case .advanced: "slider.horizontal.3"
        }
    }

    fileprivate var caption: String {
        switch self {
        case .overview: "ExUI on this Mac"
        case .models: "Models and reasoning levels reported by Codex. Choose one in the composer’s Options."
        case .permissions: "Codex defaults for this scope. Each chat can have its own permissions."
        case .memory: "Instructions from AGENTS.md and override files."
        case .mcp: "Registered tool servers and their current status."
        case .plugins: "Plugins installed through Codex."
        case .agents: "Agent definitions. Use Team in the composer to choose a lead and specialists."
        case .skills: "Reusable instructions available in this scope."
        case .hooks: "Events and handlers reported by Codex."
        case .usage: "Current plan limits and the last 30 days with indexed activity."
        case .background: "Conversations open in ExUI and external terminal sessions."
        case .account: "The Codex account on this Mac."
        case .devices: "Computers and phones signed in to this ExUI service."
        case .appearance: "Choose how ExUI looks and feels on this Mac."
        case .advanced: "Health checks reported by the local Rust service."
        }
    }
}

struct ControlCenter: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var selected = ControlPane.appearance
    @State private var filter = ""
    @State private var project = ""
    @State private var revision = 0
    @State private var page: ControlPage?
    @State private var failure: String?
    @State private var preview: Preview?
    private struct Preview: Identifiable { let id, name: String }
    private struct Request: Equatable {
        let pane: ControlPane
        let project: String?
        let online: Bool
        let revision: Int
    }

    private var projects: [Workspace] { store.folders.filter { $0.trusted && $0.exists } }
    private var request: Request {
        let scope = selected.scoped && projects.contains(where: { $0.path == project }) ? project : nil
        return Request(pane: selected, project: scope, online: store.online, revision: revision)
    }

    private func sections(_ search: String) -> [ControlPane] {
        ControlPane.allCases.filter { $0.matches(search, mayConfigure: store.can("configure")) }
    }

    var body: some View {
        GeometryReader { proxy in
            let wide = proxy.size.width >= 840
            VStack(alignment: .leading, spacing: 24) {
                HStack(spacing: 12) {
                    Text("Control Center").fontWeight(.semibold)
                    Image(systemName: "chevron.right").font(.caption)
                    Text(selected.rawValue).foregroundStyle(Brand.muted)
                    Spacer()
                    if !wide {
                        Picker("Section", selection: $selected) {
                            ForEach(sections("")) { Label($0.rawValue, systemImage: $0.icon).tag($0) }
                        }.labelsHidden().frame(maxWidth: 200)
                    }
                }
                HStack(alignment: .top, spacing: 24) {
                    if wide { navigation.frame(width: 210) }
                    ScrollView {
                        VStack(alignment: .leading, spacing: 14) {
                            HStack {
                                Text(selected.rawValue).brandHeading()
                                Spacer()
                                if ![.appearance, .overview].contains(selected) {
                                    IconButton(label: "Reload \(selected.rawValue)", icon: "arrow.clockwise") {
                                        revision += 1
                                        if selected == .usage { store.refreshUsage() }
                                    }.disabled(!store.online)
                                }
                            }
                            Text(selected.caption).foregroundStyle(Brand.muted).fixedSize(
                                horizontal: false, vertical: true)
                            if selected.scoped && !projects.isEmpty {
                                Picker("Applies to", selection: $project) {
                                    Text("User settings").tag("")
                                    ForEach(projects) {
                                        Text(($0.path as NSString).abbreviatingWithTildeInPath).tag($0.path)
                                    }
                                }.frame(maxWidth: 450)
                            }
                            if selected == .appearance {
                                AppearancePanel()
                            } else if selected == .overview {
                                overview
                            } else {
                                if selected == .usage { usage }
                                results
                                if selected == .permissions { folders }
                                browser
                            }
                        }.frame(maxWidth: 768, alignment: .leading)
                            .padding(.horizontal, 12).padding(.bottom, 30).padding(.top, 5)
                            .frame(maxWidth: .infinity)
                    }.id(selected)
                }
            }.padding(.horizontal, 22).padding(.top, 12)
        }
        .onChange(of: projects.map(\.path)) {
            if !projects.contains(where: { $0.path == project }) { project = "" }
        }
        .task(id: request) { await load(request) }
        .sheet(item: $preview) { ResourcePreview(name: $0.name, path: $0.id) }
    }

    private var navigation: some View {
        let matches = sections(filter)
        return VStack(spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("Find a setting", text: $filter).textFieldStyle(.plain)
                    .accessibilityIdentifier("settingsSearch")
                    .onSubmit { if let first = matches.first { selected = first } }
                if !filter.isEmpty {
                    IconButton(label: "Clear filter", icon: "xmark.circle.fill", size: 13) { filter = "" }
                }
            }.padding(.horizontal, 14).frame(height: 39).floating(21)
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    if matches.isEmpty { Text("No matching settings").foregroundStyle(Brand.muted).padding(12) }
                    ForEach(["", "Codex", "Extend", "Run", "App"], id: \.self) { group in
                        let panes = matches.filter { $0.group == group }
                        if !group.isEmpty && !panes.isEmpty {
                            Text(group).font(Brand.font(12, .semibold)).foregroundStyle(Brand.muted)
                                .padding(.leading, 10).padding(.top, 12).padding(.bottom, 4)
                        }
                        ForEach(panes) { pane in
                            Button {
                                selected = pane
                            } label: {
                                HStack(spacing: 11) {
                                    Image(systemName: pane.icon).frame(width: 17)
                                    Text(pane.rawValue).font(
                                        Brand.font(14, pane == selected ? .semibold : .medium))
                                }.frame(maxWidth: .infinity, minHeight: 36, alignment: .leading).padding(
                                    .horizontal, 10)
                            }.buttonStyle(ActionStyle(selected: selected == pane))
                                .accessibilityAddTraits(selected == pane ? .isSelected : [])
                                .accessibilityIdentifier("settings-\(pane.rawValue)")
                        }
                    }
                }.padding(.bottom, 18)
            }
        }
    }

    private func load(_ query: Request) async {
        page = nil
        failure = nil
        guard query.online, ![.overview, .appearance].contains(query.pane) else { return }
        guard sections("").contains(query.pane) else {
            selected = .overview
            return
        }
        do {
            let current = try await store.backend.controlPage(query.pane, project: query.project)
            if !Task.isCancelled && request == query { page = current }
        } catch {
            if !Task.isCancelled && request == query { failure = error.localizedDescription }
        }
    }

    @ViewBuilder private var results: some View {
        if !store.online {
            Text("Connect to ExUI to load this section.").foregroundStyle(Brand.muted)
        } else if let failure {
            Text(failure).textSelection(.enabled)
            Button("Try again") { revision += 1 }
        } else if let page {
            if let notice = page.notice { Text(notice).foregroundStyle(.orange) }
            if page.entries.isEmpty {
                Text(page.empty).foregroundStyle(Brand.muted).padding(.vertical, 20)
            } else {
                if selected == .usage { Text("Session history").font(Brand.font(18, .semibold)).padding(.top, 12) }
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(page.entries.indices, id: \.self) { index in
                        let entry = page.entries[index]
                        if index > 0 { Divider() }
                        HStack(spacing: 12) {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(entry.title).fontWeight(.semibold)
                                if !entry.detail.isEmpty {
                                    Text(entry.detail).font(Brand.font(13)).foregroundStyle(Brand.muted)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }.textSelection(.enabled)
                            Spacer()
                            if !entry.value.isEmpty { Text(entry.value).foregroundStyle(Brand.muted) }
                            if let path = entry.resource {
                                Button("View") { preview = Preview(id: path, name: entry.title) }
                                    .accessibilityLabel("View \(entry.title)")
                            }
                            if let id = entry.session, store.sessions.contains(where: { $0.id == id }) {
                                Button("Open") { store.navigate(.session(id)) }
                            }
                        }.padding(.vertical, 16)
                    }
                }.padding(.horizontal, 18).card()
            }
        } else {
            ProgressView("Loading \(selected.rawValue)…").controlSize(.small).padding(.vertical, 10)
        }
    }

    private var overview: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(spacing: 16) {
                LabeledContent("Rust service", value: store.connection.label)
                if let version = store.account?.version { LabeledContent("Server version", value: version) }
                LabeledContent("Sessions loaded", value: "\(store.sessions.count)")
                LabeledContent("Active sessions", value: "\(store.sessions.filter(\.active).count)")
                LabeledContent("Trusted folders", value: "\(projects.count)")
                LabeledContent(
                    "Access",
                    value: store.can("configure") ? "Full control" : store.can("chat") ? "Chat" : "View only")
            }.padding(20).card()
            folders
            browser
        }
    }

    @ViewBuilder private var folders: some View {
        if !store.folders.isEmpty {
            Text("Folders").font(Brand.font(18, .semibold)).padding(.top, 8)
            VStack(alignment: .leading, spacing: 10) {
                ForEach(store.folders) { folder in
                    HStack {
                        Image(systemName: "folder")
                        Text((folder.path as NSString).abbreviatingWithTildeInPath).lineLimit(1).truncationMode(
                            .middle
                        ).help(folder.path)
                        Spacer()
                        Text(!folder.exists ? "Missing" : folder.trusted ? "Trusted" : "Ask first")
                            .foregroundStyle(Brand.muted)
                    }
                }
            }.padding(18).card()
        }
    }

    private var browser: some View {
        Button {
            store.perform { try await $0.openWeb() }
        } label: {
            Label("Manage in the ExUI browser client", systemImage: "safari")
        }.buttonStyle(.glass).controlSize(.large).padding(.top, 8).disabled(!store.online)
    }

    @ViewBuilder private var usage: some View {
        let readings = store.online ? store.usage?.readings(now: Date()) ?? [] : []
        if readings.isEmpty {
            Text(store.usageIssue ?? "No current usage windows reported.").foregroundStyle(Brand.muted)
        }
        ForEach(readings) { reading in
            VStack(alignment: .leading, spacing: 12) {
                Text(reading.label).fontWeight(.semibold)
                ProgressView(value: reading.used, total: 100)
                Text("\(reading.used, specifier: "%.1f")% used")
                if let date = reading.reset { Text("Resets \(date.formatted())") }
                if let date = reading.estimatedLimit {
                    Text("Estimated limit \(date.formatted()) at the current average pace.")
                }
            }.padding(20).card()
        }
    }
}

private struct ResourcePreview: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @AppStorage("codeSize") private var codeSize = 13
    @State private var content: String?
    @State private var failure: String?
    let name, path: String
    var body: some View {
        VStack(alignment: .leading, spacing: 15) {
            HStack {
                Text(name).brandHeading(20)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text(path).foregroundStyle(Brand.muted).textSelection(.enabled)
            ScrollView {
                if let failure {
                    Text(failure)
                } else if let content {
                    Text(content.isEmpty ? "Empty file" : content)
                        .font(.custom("GeistMono-Regular", size: CGFloat(codeSize)))
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    ProgressView()
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .padding(24).frame(width: 690, height: 500)
        .task {
            do { content = try await store.backend.resource(path).content } catch {
                if !Task.isCancelled { failure = error.localizedDescription }
            }
        }
    }
}
