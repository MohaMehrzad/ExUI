import SwiftUI
import UniformTypeIdentifiers

struct HomeView: View {
    @Environment(WorkspaceStore.self) private var store
    private let examples = [
        (
            "Explain the project", "book",
            "Explain what this project does in plain language. Which files should I read first, and why? Don’t change anything yet."
        ),
        (
            "Find a bug", "ladybug",
            "Look for a bug that could affect a user. Explain how to reproduce it and suggest a fix. Wait for my approval before editing files."
        ),
        (
            "Plan a change", "checklist",
            "Help me plan a change to this project. Ask me what I want to change, then outline the steps and how to test them. Don’t edit any files yet."
        ),
    ]

    var body: some View {
        GeometryReader { proxy in
            let width = min(Brand.composerWidth, max(0, proxy.size.width - 48))
            let recent = store.sessions.filter { store.folder == nil || $0.cwd == store.folder }.prefix(5)
            let compact = proxy.size.height < 600 || !recent.isEmpty || !store.comparisons.isEmpty
            ScrollView {
                VStack(spacing: 0) {
                    Brand.project.resizable().scaledToFit()
                        .frame(width: compact ? 99 : 144, height: compact ? 88 : 127)
                        .shadow(color: Brand.gauge.opacity(0.14), radius: 16, y: 10).accessibilityHidden(true)
                    Text("What should we work on?")
                        .brandHeading(min(44, width / 12.4)).multilineTextAlignment(.center)
                        .padding(.top, 4)
                    Group {
                        if let folder = store.folder {
                            Text(
                                "Working in \(Text((folder as NSString).abbreviatingWithTildeInPath).fontWeight(.semibold))"
                            )
                        } else {
                            Text("Choose a folder on your Mac, then describe a task.")
                        }
                    }.font(Brand.font(16)).foregroundStyle(Brand.muted).padding(.top, 13)
                        .lineLimit(2).truncationMode(.middle).multilineTextAlignment(.center)
                    Composer(home: true).padding(.top, compact ? 24 : 36)
                    if store.draft.text.isEmpty {
                        GlassEffectContainer(spacing: 6) {
                            HStack(spacing: 12) {
                                ForEach(examples, id: \.0) { example in
                                    Button {
                                        store.draft.text = example.2
                                        store.focusRequest += 1
                                    } label: {
                                        Label(example.0, systemImage: example.1)
                                            .font(Brand.font(width < 525 ? 12 : 13, .medium)).padding(
                                                .horizontal, 4
                                            )
                                            .frame(minHeight: 25)
                                    }.buttonStyle(.glass).controlSize(.large).disabled(store.submitting)
                                }
                            }
                        }.padding(.top, 23)
                    }
                    if !store.comparisons.isEmpty || store.comparisonsIssue != nil {
                        ComparisonList().padding(.top, 24)
                    }
                    if !recent.isEmpty {
                        VStack(spacing: 4) {
                            Text("Recent sessions").font(Brand.font(13, .semibold)).foregroundStyle(Brand.muted)
                                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 12)
                            ForEach(recent) { session in
                                SessionResult(session: session) { store.navigate(.session(session.id)) }
                            }
                        }.padding(.top, 32)
                    }
                }
                .frame(width: width).padding(.top, 12).padding(.bottom, compact ? 24 : 124)
                .frame(maxWidth: .infinity, minHeight: proxy.size.height)
            }.scrollBounceBehavior(.basedOnSize)
        }
    }
}

struct Composer: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var focused: Bool
    @State private var showOptions: SettingsReview?
    @State private var showTeam: SettingsReview?
    @State private var selectingImages = false
    private var loadingImages: Bool { store.importingImages }
    let home: Bool
    private var teamActive: Bool { store.draft.team != nil && store.draft.team?.directChat != true }

    var body: some View {
        @Bindable var store = store
        VStack(alignment: .leading, spacing: 9) {
            if let warning = store.settingsIssue {
                HStack {
                    Label(warning, systemImage: "exclamationmark.triangle")
                        .font(Brand.font(13)).fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    Button("Review options") { showOptions = store.reviewSettings() }
                }.padding(.horizontal, 10)
            }
            if let accessNotice {
                Label(accessNotice, systemImage: "exclamationmark.shield")
                    .font(Brand.font(13, .medium)).foregroundStyle(Brand.warning)
                    .fixedSize(horizontal: false, vertical: true).padding(.horizontal, 10)
            }
            if let team = store.draft.team, team.directChat != true {
                let shared = [
                    team.shareMentions ? "mentioned files" : nil,
                    team.shareChanges == true ? "change excerpts and exit status" : nil,
                ].compactMap { $0 }
                if !shared.isEmpty {
                    Label(
                        "Sharing \(shared.joined(separator: " and ")) with this team",
                        systemImage: "person.2.badge.gearshape"
                    )
                    .font(Brand.font(13, .medium)).foregroundStyle(Brand.muted).padding(.horizontal, 10)
                }
            }
            if home && store.draft.ways > 1 {
                VStack(alignment: .leading, spacing: 4) {
                    Label(
                        "\(store.draft.ways) Codex sessions will use your quota.", systemImage: "square.split.2x1"
                    )
                    .font(Brand.font(13, .semibold))
                    Text(
                        "Each starts from the last Git commit, without your uncommitted changes. "
                            + (store.draft.options.permissionMode == "default"
                                ? "Codex may edit each copy. Actions needing extra permission are blocked."
                                : "Each copy uses the selected permissions.")
                    )
                    .font(Brand.font(12)).foregroundStyle(Brand.muted)
                }.fixedSize(horizontal: false, vertical: true).padding(.horizontal, 10).padding(.top, 4)
            }
            if !store.draft.images.isEmpty {
                ScrollView(.horizontal) {
                    HStack {
                        ForEach(store.draft.images) { picture in
                            HStack(spacing: 6) {
                                Attachment(picture: picture)
                                Text(picture.name).lineLimit(1).truncationMode(.middle).frame(maxWidth: 140)
                                IconButton(label: "Remove \(picture.name)", icon: "xmark.circle.fill", size: 13) {
                                    store.draft.images.removeAll { $0.id == picture.id }
                                }
                            }.padding(.leading, 10).card(12)
                        }
                    }
                }
            }
            MessageField(focused: $focused, home: home, loadingImages: loadingImages)
            HStack(spacing: 6) {
                if home { folderButton }
                if loadingImages {
                    ProgressView().controlSize(.small)
                } else {
                    IconButton(label: "Attach images", icon: "paperclip", size: 17) { selectingImages = true }
                        .disabled(store.draft.images.count >= Picture.maximumCount || store.draft.ways > 1)
                }
                if store.folder != nil && store.draft.ways == 1 {
                    Button {
                        showTeam = store.reviewSettings()
                    } label: {
                        Label("Team", systemImage: teamActive ? "person.3.fill" : "person.3")
                            .font(Brand.font(13, .medium)).lineLimit(1)
                            .frame(minHeight: 32).padding(.horizontal, 8)
                    }.buttonStyle(ActionStyle(selected: teamActive))
                        .foregroundStyle(teamActive ? Color.accentColor : Color.primary)
                        .disabled(!store.online || store.awaitingSnapshot || !store.can("session_mode"))
                        .accessibilityIdentifier("agentTeam").help("Agent team")
                }
                if home && store.workingFolder != nil && store.draft.team == nil {
                    Menu {
                        Picker("Compare solutions", selection: $store.draft.ways) {
                            Text("One way (a normal session)").tag(1)
                            ForEach(2...4, id: \.self) { n in Text("\(n) ways, side by side").tag(n) }
                        }.pickerStyle(.inline)
                    } label: {
                        Label(
                            store.draft.ways > 1 ? "\(store.draft.ways) ways" : "Compare",
                            systemImage: "square.split.2x1"
                        )
                        .font(Brand.font(13, .medium)).lineLimit(1)
                    }.menuStyle(.borderlessButton).fixedSize()
                        .accessibilityIdentifier("compareMenu")
                        .disabled(
                            loadingImages || !store.draft.images.isEmpty || !store.can("session_mode")
                                || !store.online)
                }
                Button {
                    showOptions = store.reviewSettings()
                } label: {
                    Label(optionsTitle, systemImage: "slider.horizontal.3")
                        .font(Brand.font(13, .medium)).lineLimit(1).truncationMode(.middle)
                        .frame(minHeight: 32).padding(.horizontal, 8)
                }.buttonStyle(ActionStyle()).disabled(
                    !store.online || store.awaitingSnapshot || !store.can("session_mode")
                )
                .accessibilityLabel("Options").help("Model, reasoning effort and permissions")
                Spacer(minLength: 0)
                if store.conversation?.busy == true, store.can("stop") {
                    Button {
                        store.interrupt()
                    } label: {
                        Image(systemName: "stop.fill").frame(width: 32, height: 32)
                    }.buttonStyle(.bordered).buttonBorderShape(.circle)
                        .disabled(store.acting || !store.online || store.awaitingSnapshot).help("Stop turn")
                        .accessibilityLabel("Stop turn")
                }
                Button {
                    store.submit()
                } label: {
                    ZStack {
                        let ready = store.canSend && !loadingImages
                        Circle().fill(
                            ready ? (scheme == .dark ? Color.white : Color.black) : Color.primary.opacity(0.10)
                        )
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: ready)
                        if store.submitting {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: store.conversation?.busy == true ? "text.append" : "arrow.up")
                                .font(.system(size: 17, weight: .semibold))
                                .foregroundStyle(
                                    ready ? (scheme == .dark ? Color.black : Color.white) : Brand.muted
                                )
                                .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
                                .animation(
                                    reduceMotion ? nil : .smooth(duration: 0.18), value: store.conversation?.busy)
                        }
                    }
                    .frame(width: 38, height: 38)
                }.buttonStyle(.plain)
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(!store.canSend || loadingImages)
                    .accessibilityLabel(store.conversation?.busy == true ? "Queue message" : "Send message")
                    .accessibilityIdentifier("sendMessage")
                    .help(store.folder == nil ? "Choose a folder first" : "Send message (⌘Return)")
            }
        }
        .padding(12).floating(home ? 30 : 24)
        .overlay {
            RoundedRectangle(cornerRadius: home ? 30 : 24).strokeBorder(.tint.opacity(focused ? 0.5 : 0))
                .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: focused)
                .allowsHitTesting(false)
        }
        .disabled(store.submitting)
        .sheet(item: $showOptions) { OptionsView(review: $0) }
        .sheet(item: $showTeam) { AgentTeamEditor(review: $0) }
        .dropDestination(for: URL.self, isEnabled: !loadingImages && store.draft.ways == 1) { urls, _ in
            attach(urls)
        }
        .pasteDestination(for: PastedPicture.self) { pasted in
            attach([], pasted: pasted)
        }
        .fileImporter(
            isPresented: $selectingImages, allowedContentTypes: [.image],
            allowsMultipleSelection: true
        ) { result in
            switch result {
            case .success(let urls): attach(urls)
            case .failure(let error): store.report(error)
            }
        }
        .onChange(of: store.focusRequest) { focused = true }
        .onAppear { focused = true }
    }

    private var accessNotice: String? {
        if let chat = store.conversation, chat.live {
            if chat.mode == Launch.fullAccess { return "Full access is active for this session." }
            if chat.mode == nil && store.draft.options.usesFullAccess {
                return "Full access requested. Waiting for the session to report its mode."
            }
            return nil
        }
        guard store.hasPendingFullAccess else { return nil }
        if !home { return "Full access when this session resumes." }
        if store.draft.ways > 1 { return "Full access for all \(store.draft.ways) comparison sessions." }
        return "Full access for the next session only."
    }

    private var optionsTitle: String {
        if store.draft.options.usesFullAccess && accessNotice == nil { return "Options" }
        if store.route.id != nil, store.conversation?.live != true, store.draft.options.permissionMode != "default"
        {
            return OptionsView.label(store.draft.options.permissionMode)
        }
        if let team = store.draft.team {
            return team.directChat == true ? team.workspace?.model ?? "Options" : "Options"
        }
        if let model = store.draft.options.model { return model }
        return store.draft.options.permissionMode == "default"
            ? "Options" : OptionsView.label(store.draft.options.permissionMode)
    }

    @ViewBuilder private var folderButton: some View {
        if let folder = store.workingFolder {
            Menu {
                Text(folder)
                ForEach(store.folders.filter(\.exists).prefix(8)) { workspace in
                    Button(workspace.path) { store.chooseFolder(workspace.path) }
                }
                Divider()
                Button("Browse…") { chooseFolder() }
            } label: {
                Label(URL(filePath: folder).lastPathComponent, systemImage: "folder")
                    .font(Brand.font(13, .semibold)).lineLimit(1).truncationMode(.middle)
            }.menuStyle(.borderlessButton).fixedSize(horizontal: false, vertical: true)
                .frame(minWidth: 58, maxWidth: 130).padding(.horizontal, 6).help(folder)
        } else {
            Button(action: chooseFolder) {
                Label("Choose folder", systemImage: "folder").font(Brand.font(13, .semibold))
                    .padding(.horizontal, 6).frame(minHeight: 28)
            }.buttonStyle(.glassProminent).buttonBorderShape(.capsule).controlSize(.large)
                .tint(Brand.accent).accessibilityIdentifier("chooseFolder")
        }
    }

    private func chooseFolder() {
        let picker = NSOpenPanel()
        picker.canChooseFiles = false
        picker.canChooseDirectories = true
        picker.allowsMultipleSelection = false
        picker.prompt = "Choose folder"
        if let path = store.workingFolder { picker.directoryURL = URL(filePath: path) }
        if picker.runModal() == .OK, let url = picker.url { store.chooseFolder(url.path) }
    }

    private func attach(_ urls: [URL], pasted: [PastedPicture] = []) {
        guard let token = store.beginImport(count: urls.count + pasted.count) else { return }
        Task {
            do {
                let images = try await Self.readImages(urls, pasted: pasted)
                store.completeImport(token, result: .success(images))
            } catch { store.completeImport(token, result: .failure(error)) }
        }
    }

    @concurrent private static func readImages(_ urls: [URL], pasted: [PastedPicture]) async throws -> [Picture] {
        try urls.map(Picture.load)
            + pasted.enumerated().map { offset, item in
                try Picture.prepare(item.bytes, name: "Pasted image \(offset + 1)")
            }
    }
}
