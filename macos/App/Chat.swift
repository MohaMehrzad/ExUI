import SwiftUI

private struct TranscriptPosition: Equatable {
    let atBottom: Bool
    let nearby: Bool

    init(distance: CGFloat = 0, height: CGFloat = 0) {
        atBottom = distance <= 22
        nearby = distance <= height * 2
    }
}

struct ChatView: View {
    @Environment(WorkspaceStore.self) private var store
    @AppStorage("compact") private var compact = false
    @AppStorage("codeWidth") private var width = CodeWidth.wider
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var position = TranscriptPosition()
    @State private var scrolling = false
    @State private var earlierBoundary: [Transcript.ID] = []
    @State private var request: Pending?
    @State private var details = false
    @State private var showingChanges = false
    @State private var teamReport: TeamReview?
    @State private var reading = ReplyReading()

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
                        SessionStatus(chat: conversation)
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
                    .environment(reading)
                    .onChange(of: conversation.streamRevision) {
                        reading.finish(message: conversation.committedStreamID)
                    }
                if let live = conversation.team.map(TeamReview.init),
                    !live.finished || !conversation.rows.contains(where: { $0.review?.sameRun(as: live) == true })
                {
                    TeamReportButton(review: conversation.latest(live), teamReport: $teamReport)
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
                VStack(alignment: .leading, spacing: compact ? 8 : 15) {
                    if let parent = store.parentSession {
                        HStack {
                            Label("Branched conversation", systemImage: "arrow.triangle.branch")
                            Spacer()
                            Button("Open original") { store.navigate(.session(parent)) }
                        }.font(Brand.font(13)).padding(12).card(15).messageColumn()
                    }
                    if conversation.cursor != nil {
                        Button("Load earlier messages") {
                            reading.following = false
                            earlierBoundary = Transcript(conversation.rows).entries.prefix(2).map(\.id)
                            store.loadHistory(older: true)
                        }
                        .disabled(store.historyLoading).frame(maxWidth: .infinity)
                    }
                    TranscriptRows(
                        rows: conversation.rows, activity: conversation.activity, teamReport: $teamReport
                    )
                    .equatable()
                    if !conversation.stream.isEmpty {
                        StreamingReply(source: conversation.stream)
                            .id(conversation.streamRevision)
                            .onGeometryChange(for: CGFloat.self) {
                                $0.size.height
                            } action: { height in
                                if height > 0 && reading.following && !scrolling {
                                    reader.scrollTo("bottom", anchor: .bottom)
                                }
                            }
                    } else if conversation.activity == .working {
                        HStack(spacing: 8) {
                            Image(systemName: "ellipsis")
                                .symbolEffect(
                                    .variableColor.iterative,
                                    isActive: !reduceMotion && scenePhase == .active && position.atBottom
                                )
                                .font(.system(size: 18, weight: .semibold)).accessibilityHidden(true)
                            Text(conversation.state == "stopping" ? "Stopping…" : "Working…")
                                .font(Brand.font(13, .medium))
                        }
                        .foregroundStyle(Brand.muted).frame(height: 24).messageColumn()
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
            .onChange(of: conversation.loaded, initial: true) { _, loaded in
                if loaded && reading.following { reader.scrollTo("bottom", anchor: .bottom) }
            }
            .onChange(of: conversation.rows.last?.id) {
                if reading.following && !scrolling { reader.scrollTo("bottom", anchor: .bottom) }
            }
            .onChange(of: store.historyLoading) { _, loading in
                guard !loading, let first = earlierBoundary.first else { return }
                defer { earlierBoundary = [] }
                guard !reading.following, first.message != conversation.rows.first?.id else { return }
                // A prepended call may absorb a previously unmatched result.
                // Prefer the original row, then its group, then its neighbor.
                let entries = Transcript(conversation.rows).entries
                for id in earlierBoundary {
                    if let entry = entries.first(where: { $0.id == id || $0.steps.contains { $0.id == id } }) {
                        reader.scrollTo(entry.id, anchor: UnitPoint(x: 0.5, y: 0.12))
                        break
                    }
                }
            }
            .onScrollGeometryChange(for: TranscriptPosition.self) { geometry in
                TranscriptPosition(
                    distance: geometry.contentSize.height - geometry.visibleRect.maxY,
                    height: geometry.containerSize.height)
            } action: { _, location in
                position = location
                reading.atBottom = location.atBottom
                if scrolling || location.atBottom { reading.following = location.atBottom }
            }
            .onScrollPhaseChange { old, phase, context in
                scrolling = phase == .interacting || phase == .decelerating
                if scrolling || (phase == .idle && (old == .interacting || old == .decelerating)) {
                    let geometry = context.geometry
                    reading.following = geometry.visibleRect.maxY >= geometry.contentSize.height - 22
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if !position.atBottom {
                    Button {
                        reading.following = true
                        // Don't race through a long conversation to get to the end.
                        withAnimation(reduceMotion || !position.nearby ? nil : .smooth(duration: 0.26)) {
                            reader.scrollTo("bottom", anchor: .bottom)
                        }
                    } label: {
                        Image(systemName: "arrow.down").frame(width: 25, height: 25)
                    }.buttonStyle(.glass).buttonBorderShape(.circle).accessibilityLabel("Jump to latest message")
                        .padding().transition(.opacity)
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

private struct TeamReportButton: View {
    let review: TeamReview
    @Binding var teamReport: TeamReview?
    var body: some View {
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
}

private struct SessionStatus: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let chat: Conversation

    var body: some View {
        let online = store.online
        let needsInput = chat.activity == .needsInput
        let label =
            online ? (needsInput ? "Needs you" : store.session?.stateLabel ?? "Live") : store.connection.label
        HStack(spacing: 6) {
            Image(systemName: online ? (needsInput ? "hand.raised.fill" : "circle.fill") : "wifi.slash")
                .font(.system(size: needsInput || !online ? 11 : 7))
                .foregroundStyle(needsInput ? Color.orange : chat.busy && online ? Color.accentColor : Brand.muted)
            Text(label).font(Brand.font(12, .medium)).foregroundStyle(Brand.muted).lineLimit(1)
                .contentTransition(.opacity)
        }.animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: label)
            .accessibilityElement(children: .combine)
    }
}

/// Array equality short-circuits on shared storage during text deltas.
/// Only regroup when saved rows or the activity state actually change.
private struct TranscriptRows: View, Equatable {
    let rows: [Message]
    let activity: Conversation.Activity
    @AppStorage("compact") private var compact = false
    @Binding var teamReport: TeamReview?

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.activity == rhs.activity && lhs.rows == rhs.rows
    }

    var body: some View {
        let lines = Transcript(rows).entries
        // Keep the active tail measured, including its AppKit code views. Older pages
        // load lazily, in batches so appending one row doesn't move this boundary each time.
        let older = max(0, lines.count - 24) / 24 * 24
        if older > 0 {
            LazyVStack(alignment: .leading, spacing: compact ? 8 : 15) {
                ForEach(lines.prefix(older)) { line in
                    TranscriptEntry(line: line, compact: compact, activity: .idle, teamReport: $teamReport)
                }
            }
        }
        ForEach(lines.dropFirst(older)) { line in
            TranscriptEntry(
                line: line, compact: compact, activity: line.id == lines.last?.id ? activity : .idle,
                teamReport: $teamReport)
        }
    }
}

private struct TranscriptEntry: View {
    let line: Transcript.Entry
    let compact: Bool
    let activity: Conversation.Activity
    @Binding var teamReport: TeamReview?

    var body: some View {
        if let row = line.message {
            ChatRow(row: row, identity: line.id).padding(.vertical, compact ? 1 : (row.role == .user ? 10 : 6))
        } else if let report = line.report {
            TeamReportButton(review: report, teamReport: $teamReport).messageColumn()
        } else {
            ActivityGroup(steps: line.steps, activity: activity).messageColumn()
        }
    }
}

struct ChatRow: View {
    let row: Message
    let identity: Transcript.ID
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
                }.padding(.horizontal, 17).padding(.vertical, 13)
                    .background(Color.accentColor.opacity(0.10), in: .rect(cornerRadius: 18))
                    .overlay(
                        RoundedRectangle(cornerRadius: 18).strokeBorder(.tint.opacity(0.12)).allowsHitTesting(
                            false)
                    )
                    .padding(.leading, 40).frame(maxWidth: .infinity, alignment: .trailing).messageColumn()
            case .assistant:
                ReplyView(source: row.visibleText, message: identity).equatable()
            case .tool, .note:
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
