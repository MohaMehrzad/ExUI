import SwiftUI

struct ProjectMemoryView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.dismiss) private var dismiss
    let project: String
    @State private var book: ProjectMemory?
    @State private var editor: Editor?
    @State private var problem: String?
    @State private var confirmation: Confirmation?
    @State private var reloadNeeded = false
    @State private var busy = false

    // SwiftUI can still update a text field while its editor is being dismissed.
    // Bind to this individual editor, which outlives the parent's selection.
    @MainActor @Observable fileprivate final class Editor {
        var draft: MemoryDraft
        init(_ draft: MemoryDraft) { self.draft = draft }
    }

    private struct Confirmation {
        let title, message, button: String
        let change: ProjectMemory.Change
        let destructive: Bool
    }

    private var trusted: Bool {
        store.can("configure") && store.folder == project
            && store.folders.contains { $0.path == project && $0.trusted && $0.exists }
    }
    private var available: Bool { trusted && store.online }

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Text("Project memory").brandHeading(22)
                Spacer()
                if busy { ProgressView().controlSize(.small) }
                if editor == nil {
                    Button("Refresh", systemImage: "arrow.clockwise") { Task { await load() } }
                        .labelStyle(.iconOnly).disabled(!available || busy).help("Recheck notes and source files")
                }
            }
            Label(project, systemImage: "folder").lineLimit(2).truncationMode(.middle)
                .textSelection(.enabled).foregroundStyle(Brand.muted)
            if !available {
                ContentUnavailableView(
                    "Project unavailable", systemImage: "wifi.exclamationmark",
                    description: Text("Reconnect and open Team from the same trusted folder."))
            } else if let book {
                if let editor {
                    @Bindable var active = editor
                    if reloadNeeded {
                        recovery(editor.draft)
                    } else {
                        MemoryEditor(draft: $active.draft, shared: book.shared, preview: preview)
                            .disabled(busy)
                    }
                } else {
                    library(book).disabled(busy || reloadNeeded)
                }
            } else {
                Spacer()
            }
            if let problem {
                Text(problem).textSelection(.enabled).foregroundStyle(.primary).fixedSize(
                    horizontal: false, vertical: true)
            }
            Divider()
            HStack {
                if let active = editor {
                    Button("Cancel") {
                        editor = nil
                        if !reloadNeeded { problem = nil }
                    }.keyboardShortcut(.cancelAction).accessibilityIdentifier("cancelProjectNote")
                    Spacer()
                    Button("Approve note") { save(.save(active.draft)) }
                        .buttonStyle(.glassProminent)
                        .disabled(!available || active.draft.issue != nil || reloadNeeded)
                        .accessibilityIdentifier("saveProjectNote")
                } else {
                    Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
                    Spacer()
                    if reloadNeeded || book == nil {
                        Button("Reload") { Task { await load() } }.disabled(!available)
                    } else if let book, available {
                        Button("New note", systemImage: "plus") { edit(nil, in: book) }
                            .buttonStyle(.glassProminent).disabled(book.entries.count >= 64)
                            .accessibilityIdentifier("newProjectNote")
                    }
                }
            }.controlSize(.large).disabled(busy)
        }
        .padding(22).font(Brand.font(13))
        .frame(width: 582, height: min(660, (NSScreen.main?.visibleFrame.height ?? 840) - 96))
        .interactiveDismissDisabled(busy || editor != nil)
        .task { await load() }
        .onChange(of: scenePhase) { if scenePhase == .active && store.online { store.refresh() } }
        .onChange(of: available) {
            if !available {
                confirmation = nil
                editor?.draft.clearPreview()
                if !trusted { dismiss() }
            }
        }
        .alert(
            confirmation?.title ?? "Project memory",
            isPresented: Binding(
                get: { confirmation != nil }, set: { if !$0 { confirmation = nil } }
            ), presenting: confirmation
        ) { item in
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("cancelMemoryConfirmation")
            Button(item.button, role: item.destructive ? .destructive : nil) { save(item.change) }
        } message: { item in
            Text(item.message)
        }
    }

    private func recovery(_ draft: MemoryDraft) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                Text("Unsaved draft").font(Brand.font(15, .semibold))
                Text(verbatim: draft.text).fixedSize(horizontal: false, vertical: true)
                if !draft.anchor.isEmpty { Text(verbatim: draft.anchor) }
                if !draft.related.isEmpty { Text(verbatim: draft.related) }
            }.textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func library(_ book: ProjectMemory) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                VStack(alignment: .leading, spacing: 10) {
                    Label(
                        book.shared ? "Sharing with both accounts" : "Local notes only",
                        systemImage: book.shared ? "person.2" : "lock"
                    ).font(Brand.font(15, .semibold))
                    Text(
                        "Notes belong to this folder. Git checkout roots keep separate notes for each branch and worktree. Teams can use current notes only when sharing is on."
                    )
                    .foregroundStyle(Brand.muted)
                    Button(book.shared ? "Stop sharing" : "Allow both accounts") {
                        confirmation = Confirmation(
                            title: book.shared
                                ? "Stop sharing project memory?" : "Share memory with both accounts?",
                            message: book.shared
                                ? "This stops future sharing. Information already sent stays with the recipients."
                                : "Teams can send current and future approved notes, source paths and approved file text to ChatGPT and Antigravity, including Claude. Custom Codex providers are excluded. You can stop sharing later, but you can’t recall information already sent.",
                            button: book.shared ? "Stop sharing" : "Allow sharing",
                            change: .sharing(!book.shared), destructive: false)
                    }.buttonStyle(.glass)
                }.frame(maxWidth: .infinity, alignment: .leading).padding(14).card(17)
                if book.entries.isEmpty {
                    ContentUnavailableView(
                        "No approved notes", systemImage: "note.text",
                        description: Text("Keep a project decision here and link it to the files it depends on."))
                }
                ForEach(book.entries) { entry in
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Label(
                                entry.status.label,
                                systemImage: entry.status == .current
                                    ? "checkmark.circle" : "exclamationmark.triangle")
                            Spacer()
                            Text("Expires \(entry.expiration.formatted(date: .abbreviated, time: .omitted))")
                                .foregroundStyle(Brand.muted)
                        }.font(Brand.font(12, .semibold))
                        Text(verbatim: entry.text).font(Brand.font(14)).textSelection(.enabled)
                        if let path = entry.anchor {
                            Label(path, systemImage: "doc").textSelection(.enabled)
                            if entry.includeSource {
                                Text("Source text approved").foregroundStyle(Brand.muted)
                            }
                        }
                        if !entry.dependencies.isEmpty {
                            Text("Related files · " + entry.dependencies.joined(separator: ", ")).textSelection(
                                .enabled)
                        }
                        HStack {
                            Button("Edit") { edit(entry, in: book) }
                            Button("Remove", role: .destructive) {
                                confirmation = Confirmation(
                                    title: "Remove this note?", message: String(entry.text.prefix(240)),
                                    button: "Remove note", change: .remove(entry.id), destructive: true)
                            }
                        }
                    }.padding(14).card(15)
                }
            }.padding(.vertical, 3).frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func load() async {
        guard available, !busy, editor == nil else { return }
        busy = true
        problem = nil
        defer { busy = false }
        do {
            let current = try await store.backend.projectMemory(in: project)
            guard !Task.isCancelled else { return }
            book = current
            reloadNeeded = false
        } catch {
            book = nil
            problem = error.localizedDescription
        }
    }

    private func edit(_ entry: ProjectMemory.Entry?, in book: ProjectMemory) {
        problem = nil
        editor = Editor(MemoryDraft(context: book.context(for: project), entry: entry))
    }

    private func preview() {
        guard available, !busy, !reloadNeeded, let editor else { return }
        let current = editor.draft
        editor.draft.clearPreview()
        perform {
            let source = try await store.backend.previewSource(current.anchor, in: current.context)
            editor.draft.bind(source)
        }
    }

    private func save(_ change: ProjectMemory.Change) {
        guard available, !busy, !reloadNeeded, let context = book?.context(for: project) else { return }
        perform {
            let updated = try await store.backend.changeMemory(change, in: context)
            book = updated
            editor = nil
        }
    }

    private func perform(_ operation: @escaping @MainActor () async throws -> Void) {
        busy = true
        problem = nil
        Task {
            defer { busy = false }
            do { try await operation() } catch {
                editor?.draft.clearPreview()
                switch error {
                case BackendError.rejected(409, "untrusted_folder", _), BackendError.rejected(403, _, _):
                    store.refresh()
                    dismiss()
                case BackendError.rejected(409, _, _), BackendError.uncertain:
                    reloadNeeded = true
                    problem =
                        error.localizedDescription
                        + (editor == nil ? "" : " Copy any unsaved text, then cancel and reload.")
                default: problem = error.localizedDescription
                }
            }
        }
    }
}

private struct MemoryEditor: View {
    @Binding var draft: MemoryDraft
    let shared: Bool
    let preview: () -> Void
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Project fact or decision").font(Brand.font(14, .semibold))
                    Spacer()
                    Text("\(draft.note.utf8.count) / 2,000 bytes").foregroundStyle(Brand.muted)
                }
                TextField("Describe the decision", text: $draft.text, axis: .vertical)
                    .lineLimit(3...6).accessibilityLabel("Project fact or decision").accessibilityIdentifier(
                        "projectNoteText")
                Text("Source file · Optional").fontWeight(.semibold)
                TextField("src/example.swift", text: $draft.source)
                    .accessibilityLabel("Source file").accessibilityIdentifier("projectNoteSource")
                Text(
                    "Choose a project-relative text file up to 16 KiB. Changes to the source or related files will pause use of this note."
                )
                .foregroundStyle(Brand.muted)
                if !draft.anchor.isEmpty || !draft.related.isEmpty || draft.includeSource {
                    TextField("Related files, one path per line", text: $draft.related, axis: .vertical)
                        .lineLimit(2...4).accessibilityLabel("Related files")
                    Toggle("Include the source file’s text with this note", isOn: $draft.includeSource)
                        .toggleStyle(.checkbox).accessibilityIdentifier("includeProjectSource")
                    if draft.includeSource {
                        Button("Preview source", action: preview)
                            .disabled(!MemoryDraft.validPath(draft.anchor))
                        if let source = draft.preview {
                            Text(verbatim: source.contents.text)
                                .font(.custom("GeistMono-Regular", size: 12)).textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true).frame(
                                    maxWidth: .infinity, alignment: .leading
                                )
                                .padding(11).card(12)
                            Toggle(
                                "I approve this version for both accounts when sharing is on",
                                isOn: $draft.approved
                            )
                            .toggleStyle(.checkbox).accessibilityIdentifier("approveProjectSource")
                        }
                    }
                }
                if let issue = draft.issue, !draft.note.isEmpty { Text(issue).fontWeight(.medium) }
                Text(
                    shared
                        ? "ChatGPT and Antigravity can receive approved notes now."
                        : "Sharing is off. Allowing both accounts later makes approved notes available to them.")
                Text("Leave out credentials and private data. Approval lasts 90 days.").foregroundStyle(
                    Brand.muted)
            }.padding(.vertical, 5).textFieldStyle(.roundedBorder).frame(maxWidth: .infinity, alignment: .leading)
        }.accessibilityIdentifier("projectNoteEditor")
    }
}
