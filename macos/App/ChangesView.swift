import SwiftUI

struct ChangesView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @AppStorage("codeSize") private var codeSize = 13
    let sessionID: String
    let folder: String?
    let changes: SessionChanges
    let hasOlder: Bool
    @State private var selecting = false
    @State private var selection: RewindTarget?
    @State private var preview: RewindPlan?
    @State private var confirming: RewindPlan?
    @State private var problem: String?
    @State private var applying = false
    @State private var restored: RewindPlan?

    init(chat: Conversation) {
        sessionID = chat.id
        folder = chat.folder
        changes = SessionChanges(rows: chat.rows)
        hasOlder = chat.cursor != nil
    }

    private var epoch: Int64? {
        guard store.online, !store.awaitingSnapshot, let chat = store.conversation,
            chat.id == sessionID, chat.state == "idle", chat.pending.isEmpty, chat.queue.isEmpty
        else { return nil }
        return chat.epoch
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 15) {
            HStack {
                Text(selecting ? "Rewind files" : "Changes").brandHeading(22)
                Spacer()
                if let folder {
                    Label(URL(filePath: folder).lastPathComponent, systemImage: "folder")
                        .lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary).help(folder)
                }
            }
            if let restored {
                success(restored)
            } else if selecting {
                prompts
            } else {
                evidence
            }
            Divider()
            HStack {
                if selecting && restored == nil {
                    Button("Back") {
                        selection = nil
                        selecting = false
                    }.disabled(applying)
                }
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction).disabled(applying)
                if restored == nil {
                    if selecting {
                        Button("Rewind files", role: .destructive) { confirming = preview }
                            .disabled(!canApply)
                            .accessibilityIdentifier("confirmPreview")
                    } else {
                        Button("Rewind…") { selecting = true }
                            .buttonStyle(.glass)
                            .disabled(epoch == nil || changes.turns.isEmpty)
                            .accessibilityIdentifier("showRewind")
                    }
                }
            }.controlSize(.large)
        }
        .font(Brand.font(13)).padding(22).frame(width: 632, height: 470)
        .interactiveDismissDisabled(applying)
        .onChange(of: epoch) {
            if !applying {
                selection = nil
                preview = nil
                confirming = nil
            }
        }
        .task(id: selection) { await load(selection) }
        .alert(
            "Rewind these files?",
            isPresented: Binding(
                get: { confirming != nil }, set: { if !$0 { confirming = nil } }
            ), presenting: confirming
        ) { plan in
            Button("Cancel", role: .cancel) {}
            Button("Rewind files", role: .destructive) { apply(plan) }
                .accessibilityIdentifier("applyRewind")
        } message: { plan in
            Text(
                "Restore \(plan.files.count) \(plan.files.count == 1 ? "file" : "files") to before “\(plan.target.turn.title)”? This replaces recorded edits from that prompt onward. Your conversation stays intact."
            )
        }
    }

    private var evidence: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(
                "Completed edits in the loaded conversation. The working folder may have changed since these edits ran."
            )
            .foregroundStyle(Brand.muted).fixedSize(horizontal: false, vertical: true)
            if hasOlder {
                Text("Load earlier messages in the chat to include older prompts.").foregroundStyle(Brand.muted)
            }
            if changes.failed > 0 { Text("Failed edits excluded · \(changes.failed)").foregroundStyle(.secondary) }
            if changes.files.isEmpty {
                ContentUnavailableView(
                    "No completed file edits", systemImage: "doc.text.magnifyingglass",
                    description: Text("Edits reported by the session will appear here."))
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(changes.files) { file in
                            DisclosureGroup {
                                ForEach(Array(file.edits.enumerated()), id: \.offset) { _, edit in
                                    VStack(alignment: .leading, spacing: 6) {
                                        if let before = edit.before { excerpt("Before", before, .red) }
                                        excerpt("After", edit.after, .green)
                                    }.padding(.top, 10)
                                }
                            } label: {
                                HStack {
                                    Image(systemName: "doc.text")
                                    Text(file.displayPath(in: folder)).lineLimit(2).truncationMode(.middle).help(
                                        file.id)
                                    Spacer()
                                    Text(file.edits.count == 1 ? file.edits[0].tool : "\(file.edits.count) edits")
                                        .foregroundStyle(.secondary)
                                }
                            }.padding(13).card(14)
                        }
                    }.padding(.vertical, 3)
                }
            }
            if epoch == nil {
                Text("A running, idle session is needed to preview a rewind.").foregroundStyle(.secondary)
            }
        }.frame(maxHeight: .infinity, alignment: .topLeading)
    }

    private func excerpt(_ label: String, _ text: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label).font(Brand.font(11, .semibold)).foregroundStyle(.secondary)
            Text(verbatim: text.isEmpty ? "(empty)" : String(text.prefix(8000)))
                .font(.custom("GeistMono-Regular", size: CGFloat(codeSize)))
                .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            if text.utf8.count > 8000 && text.count > 8000 {
                Text("Showing the first 8,000 characters.").font(.caption)
            }
        }.padding(9).frame(maxWidth: .infinity, alignment: .leading)
            .background(color.opacity(0.08), in: .rect(cornerRadius: 9))
    }

    private var prompts: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Before which prompt?").font(Brand.font(14, .semibold))
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(changes.turns.reversed()) { turn in
                        Button {
                            guard let epoch else { return }
                            let target = RewindTarget(session: sessionID, epoch: epoch, turn: turn)
                            guard selection != target else { return }
                            preview = nil
                            problem = nil
                            selection = target
                        } label: {
                            HStack(spacing: 9) {
                                Image(systemName: selection?.turn == turn ? "checkmark.circle.fill" : "circle")
                                    .foregroundStyle(selection?.turn == turn ? Brand.accent : Brand.muted)
                                Text(turn.title).lineLimit(2).multilineTextAlignment(.leading)
                                Spacer()
                            }.padding(8).contentShape(Rectangle())
                        }.buttonStyle(ActionStyle()).accessibilityLabel(turn.title).disabled(
                            applying || epoch == nil)
                    }
                }
            }.frame(maxHeight: 132)
            Divider()
            Group {
                if let restoredError = problem {
                    Text(restoredError).textSelection(.enabled)
                } else if let plan = preview, plan.target == selection {
                    Text("Remove \(plan.deletions) lines · Restore \(plan.insertions) lines")
                        .font(Brand.font(13, .semibold))
                    ScrollView {
                        VStack(alignment: .leading, spacing: 5) {
                            ForEach(plan.files, id: \.self) { path in
                                Label(path, systemImage: "doc").textSelection(.enabled)
                            }
                        }.frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if applying {
                        ProgressView("Rewinding…").controlSize(.small)
                    } else if !store.can("discard") {
                        Text("This device can preview changes only.")
                    }
                } else if epoch == nil {
                    Text("Wait for the session to be idle, then select a prompt.")
                } else if selection != nil {
                    ProgressView("Checking the recorded edits…").controlSize(.small)
                } else {
                    Text("Select a prompt to preview changes to files. Your conversation will stay intact.")
                        .foregroundStyle(Brand.muted)
                }
            }
            Spacer(minLength: 0)
        }
    }

    private func success(_ plan: RewindPlan) -> some View {
        ContentUnavailableView(
            "Files rewound", systemImage: "checkmark.circle",
            description: Text(
                "Restored \(plan.files.count) \(plan.files.count == 1 ? "file" : "files"). Your conversation is unchanged."
            ))
    }

    private var canApply: Bool {
        guard let preview, preview.target == selection, !applying, problem == nil else { return false }
        return store.can("discard") && store.canPreviewRewind(preview.target)
    }

    private func load(_ target: RewindTarget?) async {
        guard let target else { return }
        do {
            let plan = try await store.backend.previewRewind(target)
            guard !Task.isCancelled, selection == target else { return }
            preview = plan
        } catch {
            if !Task.isCancelled, selection == target {
                problem = error.localizedDescription
                selection = nil
            }
        }
    }

    private func apply(_ plan: RewindPlan) {
        guard canApply, plan == preview else { return }
        applying = true
        Task {
            defer { applying = false }
            do {
                try await store.rewind(plan)
                restored = plan
            } catch {
                preview = nil
                selection = nil
                problem = error.localizedDescription
            }
        }
    }
}
