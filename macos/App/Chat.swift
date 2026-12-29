import SwiftUI

struct ChatView: View {
    @Environment(WorkspaceStore.self) private var store
    @AppStorage("compact") private var compact = false
    @AppStorage("codeWidth") private var width = CodeWidth.wider
    @State private var follow = true
    @State private var request: Pending?
    @State private var details = false
    @State private var showingChanges = false
    @State private var teamReport: TeamReview?

    var body: some View {
        if let conversation = store.conversation {
            VStack(spacing: 8) {
                HStack(spacing: 10) {
                    if let group = store.comparisons.first(where: {
                        $0.attempts.contains { $0.sessionId == conversation.id }
                    }) {
                        Button {
                            store.navigate(.comparison(group.id))
                        } label: {
                            Label("Compare", systemImage: "chevron.left")
                        }.buttonStyle(.borderless)
                    }
                    Text(store.session?.name ?? conversation.title ?? "New session")
                        .font(Brand.font(15, .semibold)).lineLimit(1)
                    if conversation.live {
                        Label(
                            store.online ? (store.session?.stateLabel ?? "Live") : store.connection.label,
                            systemImage: store.online ? "circle.fill" : "wifi.slash"
                        )
                        .font(Brand.font(11)).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if let path = store.folder {
                        Text(URL(filePath: path).lastPathComponent).font(Brand.font(12)).foregroundStyle(
                            .secondary
                        )
                        .lineLimit(1).truncationMode(.middle).help(path)
                    }
                    Button("Changes", systemImage: "doc.text.magnifyingglass") { showingChanges = true }
                        .buttonStyle(.borderless).fixedSize()
                        .disabled(!conversation.loaded || store.historyLoading)
                        .accessibilityIdentifier("showChanges")
                    SessionActions(sessionID: conversation.id)
                    IconButton(label: "Session details", icon: "sidebar.right") { details.toggle() }
                        .popover(isPresented: $details) { summary(conversation) }
                }.padding(.horizontal, 22)
                if let message = conversation.warning ?? conversation.notice {
                    Text(message).font(Brand.font(13)).foregroundStyle(.secondary).lineLimit(4).textSelection(
                        .enabled)
                }
                transcript(conversation)
                if let live = conversation.team.map(TeamReview.init),
                    !live.finished || !conversation.rows.contains(where: { $0.review?.sameRun(as: live) == true })
                {
                    reportButton(conversation.latest(live))
                }
                if let input = conversation.pending.first {
                    HStack {
                        Image(systemName: "hand.raised").foregroundStyle(.orange)
                        Text(input.title).fontWeight(.semibold).lineLimit(2)
                        Spacer()
                        Button("Review request") { request = input }.buttonStyle(.borderedProminent)
                            .disabled(!store.online || store.awaitingSnapshot)
                    }.padding(12).card().frame(maxWidth: Brand.composerWidth)
                }
                queuedMessages(conversation)
                if store.session?.external == true || store.session?.archived == true {
                    Text(
                        store.session?.archived == true
                            ? "Restore this session to send a message."
                            : "This conversation is open in a terminal."
                    )
                    .font(Brand.font(13)).foregroundStyle(.secondary)
                } else {
                    Composer(home: false).frame(maxWidth: Brand.composerWidth)
                }
            }
            .padding(.horizontal, 20).padding(.bottom, 18)
            .onChange(of: conversation.pending.map(\.id)) {
                if let request, !conversation.pending.contains(where: { $0.id == request.id }) {
                    self.request = nil
                }
            }
            .sheet(item: $request) { ApprovalView(input: $0) }
            .sheet(isPresented: $showingChanges) { ChangesView(chat: conversation) }
            .sheet(isPresented: Binding(get: { teamReport != nil }, set: { if !$0 { teamReport = nil } })) {
                if let teamReport {
                    let current = conversation.latest(teamReport)
                    let original = conversation.rows.first { $0.id == current.run["messageId"].text }?.text
                    TeamReport(review: current, sessionID: conversation.id, original: original)
                }
            }
        }
    }

    private func reportButton(_ review: TeamReview) -> some View {
        Button {
            teamReport = review
        } label: {
            HStack(spacing: 9) {
                Image(systemName: review.warnings.isEmpty ? "person.3" : "exclamationmark.triangle")
                    .foregroundStyle(review.warnings.isEmpty ? Color.accentColor : .orange)
                Text(review.lead).fontWeight(.semibold).lineLimit(1)
                Text(review.phase).foregroundStyle(.secondary)
                Spacer()
                if !review.assignments.isEmpty { Text(review.progress).lineLimit(1) }
                Image(systemName: "chevron.right")
            }.font(Brand.font(13)).padding(10)
        }
        .buttonStyle(ActionStyle()).frame(maxWidth: Brand.composerWidth)
        .accessibilityLabel("Team report, \(review.lead)").accessibilityValue(review.phase)
    }

    @ViewBuilder private func queuedMessages(_ conversation: Conversation) -> some View {
        let recovery = store.recoverable
        if !conversation.queue.isEmpty || !recovery.isEmpty {
            ScrollView {
                VStack(spacing: 4) {
                    ForEach(Array(conversation.queue.enumerated()), id: \.element.id) { index, entry in
                        HStack {
                            Text(entry.state.capitalized).fontWeight(.semibold)
                            Text(entry.preview).lineLimit(1).help(entry.preview)
                            Spacer()
                            IconButton(label: "Cancel queued message \(index + 1)", icon: "xmark.circle") {
                                store.perform {
                                    try await $0.control(
                                        conversation.id, "cancel_async_message",
                                        body: ["message_uuid": .string(entry.id)])
                                }
                            }.disabled(
                                store.acting || !store.can("stop") || !store.online || store.awaitingSnapshot)
                        }.font(Brand.font(12))
                    }
                    ForEach(recovery) { item in
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(item.text).font(Brand.font(13, .semibold))
                                Text(item.preview).font(Brand.font(12)).lineLimit(1).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Button("Restore draft") { store.restore(item.id) }
                                .disabled(store.draft.hasContent || store.submitting || store.importingImages)
                                .help(
                                    store.draft.hasContent
                                        ? "Finish your current draft first." : "Restore this draft without sending"
                                )
                            IconButton(label: "Discard cancelled draft", icon: "xmark", size: 12) {
                                store.discardRecovery(item.id)
                            }
                        }.padding(10).card()
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .defaultScrollAnchor(.bottom, for: .sizeChanges)
            .frame(maxWidth: Brand.composerWidth)
            .frame(height: min(114, CGFloat(conversation.queue.count * 36 + recovery.count * 64)))
            .accessibilityIdentifier("messageQueue")
        }
    }

    private func transcript(_ conversation: Conversation) -> some View {
        ScrollViewReader { reader in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: compact ? 10 : 22) {
                    if let parent = store.parentSession {
                        HStack {
                            Label("Branched conversation", systemImage: "arrow.triangle.branch")
                            Spacer()
                            Button("Open original") { store.navigate(.session(parent)) }
                        }.font(Brand.font(13)).padding(12).card(15).messageColumn()
                    }
                    if conversation.cursor != nil {
                        Button("Load earlier messages") {
                            follow = false
                            store.loadHistory(older: true)
                        }
                        .disabled(store.historyLoading).frame(maxWidth: .infinity)
                    }
                    ForEach(conversation.rows) { row in
                        ChatRow(row: row)
                        if let report = row.review, !report.direct || !report.warnings.isEmpty {
                            reportButton(report).messageColumn()
                        }
                    }
                    if !conversation.stream.isEmpty {
                        Text(conversation.stream).font(Brand.font(15)).lineSpacing(4).textSelection(.enabled)
                            .messageColumn()
                    } else if conversation.busy && conversation.pending.isEmpty {
                        HStack(spacing: 9) {
                            ProgressView().controlSize(.small)
                            Text("Working…").font(Brand.font(13)).foregroundStyle(.secondary)
                        }.messageColumn()
                    } else if conversation.rows.isEmpty && !conversation.loaded {
                        if store.historyLoading {
                            ProgressView("Loading conversation…")
                        } else {
                            Button("Retry loading messages") { store.reload() }
                        }
                    } else if conversation.rows.isEmpty {
                        Text(
                            store.parentSession == nil
                                ? "No messages yet." : "Earlier messages are in the original session."
                        )
                        .foregroundStyle(.secondary).messageColumn()
                    }
                    Color.clear.frame(height: 1).id("bottom")
                }.padding(.vertical, 18).frame(maxWidth: width.width, alignment: .leading)
                    .frame(maxWidth: .infinity).padding(.horizontal, 8)
            }
            .accessibilityLabel("Conversation")
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .defaultScrollAnchor(.top, for: .alignment)
            .onScrollPhaseChange { _, phase, context in
                if phase == .idle || phase == .interacting {
                    let geometry = context.geometry
                    follow = geometry.visibleRect.maxY >= geometry.contentSize.height - 65
                }
            }
            .onChange(of: conversation.rows.last?.id) { if follow { reader.scrollTo("bottom") } }
            .onChange(of: conversation.stream.count) { if follow { reader.scrollTo("bottom") } }
            .overlay(alignment: .bottomTrailing) {
                if !follow {
                    Button {
                        follow = true
                        reader.scrollTo("bottom")
                    } label: {
                        Image(systemName: "arrow.down").frame(width: 25, height: 25)
                    }.buttonStyle(.glass).buttonBorderShape(.circle).accessibilityLabel("Jump to latest message")
                        .padding()
                }
            }
        }
    }

    private func summary(_ chat: Conversation) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Session details").font(Brand.font(16, .semibold))
            if let folder = store.folder {
                Text(folder).textSelection(.enabled)
                ProjectStatus(folder: folder)
            }
            Divider()
            LabeledContent("Model", value: chat.model ?? store.session?.model ?? "Default")
            LabeledContent("Reasoning", value: chat.effort ?? "Default")
            if let mode = chat.mode {
                LabeledContent(chat.live ? "Permissions" : "Last permissions", value: OptionsView.label(mode))
            }
            LabeledContent("Messages loaded", value: "\(chat.rows.count)")
            Button("Open ExUI in browser") { store.perform { try await $0.openWeb() } }
        }.padding(20).frame(width: 360)
    }
}

extension View {
    func messageColumn() -> some View {
        frame(maxWidth: 820, alignment: .leading).frame(maxWidth: .infinity)
    }
}

struct ChatRow: View {
    let row: Message
    @AppStorage("codeSize") private var codeSize = 13
    var body: some View {
        Group {
            switch row.role {
            case .user:
                VStack(alignment: .trailing, spacing: 10) {
                    if !row.pictures.isEmpty {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 90, maximum: 112))], alignment: .trailing)
                        {
                            ForEach(row.pictures) { picture in Attachment(picture: picture, size: 90) }
                        }.frame(maxWidth: CGFloat(min(row.pictures.count, 4)) * 105)
                    }
                    if !row.text.isEmpty {
                        Text(row.text).font(Brand.font(15)).lineSpacing(4).textSelection(.enabled)
                    }
                }.padding(.horizontal, 17).padding(.vertical, 13).card(18)
                    .padding(.leading, 40).frame(maxWidth: .infinity, alignment: .trailing).messageColumn()
            case .assistant:
                ReplyView(source: row.visibleText).equatable()
            case .tool:
                DisclosureGroup {
                    Text(row.text).font(.custom("GeistMono-Regular", size: CGFloat(codeSize)))
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(.top, 8)
                } label: {
                    Label(row.heading ?? "Tool", systemImage: row.failed ? "exclamationmark.triangle" : "terminal")
                        .font(Brand.font(13, .medium))
                }.padding(12).card(14)
            case .note:
                Text(row.text).foregroundStyle(.secondary).font(Brand.font(13)).textSelection(.enabled)
                    .messageColumn()
            }
        }.contextMenu {
            if !row.visibleText.isEmpty { Button("Copy") { copy(row.visibleText) } }
        }
    }

    private func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
