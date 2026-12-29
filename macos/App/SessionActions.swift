import SwiftUI
import UniformTypeIdentifiers

struct SessionActions: View {
    @Environment(WorkspaceStore.self) private var store
    let sessionID: String
    @State private var pendingExport: SessionExport?
    @State private var save = false
    @State private var exporting = false
    @State private var branching = false
    @State private var stopping: Int64?

    var body: some View {
        Menu {
            Button("Branch conversation…", systemImage: "arrow.triangle.branch") { branching = true }
                .disabled(
                    !store.can("chat") || store.folder == nil || store.acting || store.submitting
                        || store.importingImages || store.conversation?.busy == true
                        || store.session?.archived == true)
            Button("Export Markdown…", systemImage: "square.and.arrow.up", action: prepareExport)
                .disabled(exporting)
            Button("Copy session ID", systemImage: "doc.on.doc") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(sessionID, forType: .string)
            }
            if let current = store.conversation, current.live, store.can("stop") {
                Divider()
                Button("Stop process…", systemImage: "stop.circle") { stopping = current.epoch }
                    .disabled(
                        store.acting || store.submitting || current.state != "idle" || !current.pending.isEmpty
                            || !current.queue.isEmpty)
            }
        } label: {
            Image(systemName: "ellipsis.circle").font(.system(size: 17, weight: .medium))
        }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            .disabled(!store.online || store.awaitingSnapshot).accessibilityLabel("Session actions")
            .help("Session actions")
            .confirmationDialog(
                "Stop this session’s process?",
                isPresented: Binding(
                    get: { stopping != nil }, set: { if !$0 { stopping = nil } }
                ), titleVisibility: .visible, presenting: stopping
            ) { epoch in
                Button("Stop process", role: .destructive) {
                    guard !store.awaitingSnapshot, store.conversation?.epoch == epoch else { return }
                    store.perform { try await $0.stopSession(sessionID, epoch: epoch) }
                }
            } message: { _ in
                Text("The saved conversation remains available. Your next message can resume it.")
            }
            .sheet(isPresented: $branching) {
                if let folder = store.folder {
                    BranchSheet(sessionID: sessionID, path: folder, initial: store.draft.options)
                }
            }
            .fileExporter(
                isPresented: $save, document: pendingExport.map { MarkdownDocument(text: $0.markdown) },
                contentType: MarkdownDocument.markdown, defaultFilename: pendingExport?.suggestedName
            ) { result in
                pendingExport = nil
                if case .failure(let error) = result { store.report(error) }
            }
    }

    private func prepareExport() {
        guard !exporting else { return }
        exporting = true
        Task {
            defer { exporting = false }
            do {
                let document = try await store.backend.export(sessionID)
                guard store.route.id == sessionID else { return }
                pendingExport = document
                save = true
            } catch { store.report(error) }
        }
    }
}

private struct MarkdownDocument: FileDocument {
    static let markdown = UTType(filenameExtension: "md", conformingTo: .plainText) ?? .plainText
    static var readableContentTypes: [UTType] { [markdown] }
    let text: String
    init(text: String) { self.text = text }
    init(configuration: ReadConfiguration) throws {
        guard let bytes = configuration.file.regularFileContents, let string = String(data: bytes, encoding: .utf8)
        else { throw CocoaError(.fileReadCorruptFile) }
        text = string
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: Data(text.utf8))
    }
}

private struct BranchSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let sessionID, path: String
    let initial: Launch
    @State private var checked: CheckedFolder?
    @State private var working = false
    @State private var mode = "dontAsk"
    @State private var confirmFullAccess = false
    @State private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Branch conversation").brandHeading(22)
            Text(
                "Continue in a new session using the same project folder. Both sessions can see changes to its files. Your unsent draft stays in this session."
            )
            .foregroundStyle(Brand.muted).fixedSize(horizontal: false, vertical: true)
            Label(path, systemImage: "folder").textSelection(.enabled)
            PermissionPicker(mode: $mode).disabled(!store.can("session_mode"))
            if let checked, !checked.trusted {
                Label(
                    "Project hooks, MCP servers and settings can run code. Only continue if you trust this folder.",
                    systemImage: "exclamationmark.triangle"
                ).foregroundStyle(.orange)
            }
            if let failure { Text(failure).foregroundStyle(.red).textSelection(.enabled) }
            HStack {
                if working || (checked == nil && failure == nil) { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(checked?.trusted == false ? "Trust and branch" : "Create branch") {
                    if mode == Launch.fullAccess {
                        confirmFullAccess = true
                    } else {
                        create(confirmedFullAccess: false)
                    }
                }
                .buttonStyle(.glassProminent).keyboardShortcut(.defaultAction)
                .disabled(
                    checked == nil || !store.online
                        || (checked?.trusted == false && !store.can("trust_folder")))
            }
        }
        .padding(22).frame(width: 475)
        .disabled(working).interactiveDismissDisabled(working)
        .fullAccessConfirmation(
            $confirmFullAccess, scope: "the new branch", folder: path, cancel: { mode = "dontAsk" },
            allow: { create(confirmedFullAccess: true) }
        )
        .task {
            if ["dontAsk", "plan", "default", "acceptEdits"].contains(initial.permissionMode) {
                mode = initial.permissionMode
            }
            do {
                let result = try await store.backend.check(path)
                guard result.path == path else { throw BackendError.invalid("The original folder changed.") }
                checked = result
            } catch { if !Task.isCancelled { failure = error.localizedDescription } }
        }
    }

    private func create(confirmedFullAccess: Bool) {
        guard let checked, !working else { return }
        working = true
        var options = initial
        options.permissionMode = mode
        Task {
            defer { working = false }
            do {
                try await store.fork(
                    sessionID, folder: path, trustReviewed: !checked.trusted, options: options,
                    confirmedFullAccess: confirmedFullAccess)
                dismiss()
            } catch {
                self.checked = nil
                failure = error.localizedDescription
            }
        }
    }
}

struct ProjectStatus: View {
    @Environment(WorkspaceStore.self) private var store
    let folder: String
    @State private var status: GitStatus?
    @State private var issue: String?
    var body: some View {
        Group {
            if let status, status.isRepo {
                LabeledContent("Git branch", value: status.branch ?? "Detached HEAD")
                LabeledContent("Changed files", value: "\(status.changed)")
            } else if let issue {
                Text(issue).font(.caption).foregroundStyle(Brand.muted)
            } else {
                Color.clear.frame(height: 0)
            }
        }
        .task(id: folder) {
            status = nil
            issue = nil
            guard store.folders.contains(where: { $0.exists && $0.trusted && $0.path == folder }) else { return }
            do {
                let value = try await store.backend.gitStatus(folder)
                if !Task.isCancelled { status = value }
            } catch { if !Task.isCancelled { issue = error.localizedDescription } }
        }
    }
}
