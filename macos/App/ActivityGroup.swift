import SwiftUI

/// A disclosure should open below the pointer, even at the end of a live transcript.
@MainActor func revealInPlace(reduceMotion: Bool, reading: ReplyReading? = nil, change: () -> Void) {
    var transaction = Transaction(animation: reduceMotion ? nil : .smooth(duration: 0.22))
    transaction.scrollContentOffsetAdjustmentBehavior = .disabled
    reading?.holdPosition(in: &transaction)
    withTransaction(transaction, change)
}

extension ToolStep.Kind {
    fileprivate var symbol: String {
        switch self {
        case .command: "terminal"
        case .search: "magnifyingglass"
        case .read: "doc.text"
        case .edit: "pencil"
        case .agent: "person.2"
        case .plan: "checklist"
        case .tool: "wrench.and.screwdriver"
        case .result: "text.alignleft"
        }
    }
}

struct ActivityGroup: View {
    let steps: [ToolStep]
    let activity: Conversation.Activity
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(ReplyReading.self) private var reading
    @State private var expanded = false
    @State private var limit = 12
    @State private var failuresOnly = false

    var body: some View {
        let failed = steps.filter { $0.output?.failed == true }
        let status = steps.contains { $0.output == nil } ? activity : .idle
        let counts = steps.reduce(into: [ToolStep.Kind: Int]()) { $0[$1.kind, default: 0] += 1 }
        let kinds = ToolStep.Kind.allCases.filter { counts[$0] != nil }
        let labels = steps.count == 1 ? steps.map(\.title) : kinds.map { $0.label(counts[$0] ?? 0) }
        VStack(alignment: .leading, spacing: 4) {
            Button {
                revealInPlace(reduceMotion: reduceMotion, reading: reading) { expanded.toggle() }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 10, weight: .semibold)).rotationEffect(.degrees(expanded ? 90 : 0))
                    if steps.count == 1, let first = steps.first {
                        Label(first.title, systemImage: first.symbol).lineLimit(1)
                    } else {
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 16) {
                                ForEach(kinds, id: \.self) { kind in
                                    Label(kind.label(counts[kind] ?? 0), systemImage: kind.symbol)
                                }
                            }.fixedSize()
                            Label("\(steps.count) actions", systemImage: "list.bullet")
                        }
                    }
                    if !failed.isEmpty {
                        Label("\(failed.count) failed", systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(Brand.warning).fixedSize()
                    }
                    if status == .needsInput {
                        Image(systemName: "hand.raised.fill").foregroundStyle(Brand.warning)
                    } else if status == .working {
                        Image(systemName: "hourglass").foregroundStyle(.tint)
                    }
                }
                .font(Brand.font(12, .medium)).foregroundStyle(Brand.muted)
                .padding(.horizontal, 8).frame(minHeight: 30)
            }
            .buttonStyle(ActionStyle())
            .accessibilityLabel(
                labels.joined(separator: ", ") + (failed.isEmpty ? "" : ", \(failed.count) failed")
                    + (status == .needsInput ? ", waiting for you" : status == .working ? ", in progress" : "")
            )
            .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            .accessibilityIdentifier("activityGroup")
            .help(expanded ? "Hide activity" : "Show activity")
            if expanded {
                VStack(alignment: .leading, spacing: 2) {
                    let filtered = failuresOnly && !failed.isEmpty ? failed : steps
                    if !failed.isEmpty && steps.count > 12 {
                        Button(failuresOnly ? "Show all actions" : "Only show failures") {
                            revealInPlace(reduceMotion: reduceMotion, reading: reading) { failuresOnly.toggle() }
                        }.buttonStyle(.borderless).contentTransition(.identity)
                            .foregroundStyle(.tint).padding(.leading, 8)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(filtered.prefix(limit)) { step in
                            ActivityRow(step: step, live: activity != .idle, inline: steps.count == 1)
                        }
                    }
                    .clipped()
                    if limit < filtered.count {
                        Button("Show \(min(24, filtered.count - limit)) more actions") {
                            revealInPlace(reduceMotion: reduceMotion, reading: reading) { limit += 24 }
                        }.buttonStyle(.borderless).foregroundStyle(.tint).padding(8)
                    }
                }
                .padding(.leading, 13)
                .overlay(alignment: .leading) {
                    Capsule().fill(.primary.opacity(0.14)).frame(width: 1.5).accessibilityHidden(true)
                }
                .padding(.leading, 11)
                .transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        // New content has its final height while the following reply is still moving.
        .clipped()
    }
}

extension ToolStep {
    fileprivate var symbol: String { name == "AskUserQuestion" ? "questionmark.bubble" : kind.symbol }
}

private struct ActivityRow: View {
    let step: ToolStep
    let live: Bool
    let inline: Bool
    @State private var open: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(ReplyReading.self) private var reading

    init(step: ToolStep, live: Bool, inline: Bool) {
        self.step = step
        self.live = live
        self.inline = inline
        // A second live action should not close the output already being read.
        _open = State(initialValue: inline)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if !inline { header }
            if open || inline {
                ToolDetails(step: step, live: live).padding(.leading, 8).transition(.opacity)
            }
        }
        .clipped()
    }

    private var header: some View {
        Button {
            revealInPlace(reduceMotion: reduceMotion, reading: reading) { open.toggle() }
        } label: {
            HStack(spacing: 9) {
                Image(systemName: step.symbol).frame(width: 16).foregroundStyle(Brand.muted)
                Text(step.title).font(Brand.font(13, .medium)).lineLimit(1)
                if let preview = step.preview {
                    Text(verbatim: preview)
                        .font(step.kind == .command ? .custom("GeistMono-Regular", size: 12) : Brand.font(12))
                        .lineLimit(1).truncationMode(.middle).foregroundStyle(Brand.muted).layoutPriority(-1)
                }
                Spacer(minLength: 0)
                if let output = step.output {
                    if output.failed {
                        Label(output.outcome ?? "Failed", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(Brand.warning).fixedSize()
                    } else {
                        Image(systemName: "checkmark").foregroundStyle(.secondary)
                            .accessibilityLabel("Result available")
                            .accessibilityRemoveTraits(.isSelected)
                    }
                } else {
                    Text(live ? "Awaiting result" : "No result").foregroundStyle(Brand.muted)
                }
                Image(systemName: "chevron.right").font(.system(size: 10, weight: .medium))
                    .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(.secondary)
            }
            .font(Brand.font(12, .medium))
            .padding(.horizontal, 8).frame(minHeight: 31)
        }
        .buttonStyle(ActionStyle()).accessibilityValue(open ? "Expanded" : "Collapsed")
        .accessibilityIdentifier("activityStep")
    }
}

private struct ToolDetails: View {
    let step: ToolStep
    let live: Bool
    @State private var showInput = false
    @State private var editLimit = 3
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(ReplyReading.self) private var reading

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            switch step.presentation {
            case .snippet(let title, let content, let language):
                CodeBlock(text: content, language: language, title: title, previewLines: 8)
                if step.input.fields.count > 1 { fullInputButton }
            case .edits(let path, let items):
                Label(path, systemImage: "doc.text")
                    .foregroundStyle(Brand.muted).lineLimit(2).truncationMode(.middle).help(path)
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(items.indices.prefix(editLimit), id: \.self) { index in
                        EditPreview(edit: items[index], path: path)
                    }
                }
                .clipped()
                if items.count > editLimit {
                    Button("Show \(min(3, items.count - editLimit)) more edits") {
                        revealInPlace(reduceMotion: reduceMotion, reading: reading) { editLimit += 3 }
                    }.buttonStyle(.borderless)
                }
                fullInputButton
            case .raw:
                if step.input != .null { fullInput }
            }
            if let output = step.output {
                ToolResultView(
                    saved: output, language: step.kind == .read ? CodeSyntax.language(forFile: step.path) : "text"
                )
                .id(output.preview)
            } else {
                Text(live ? "Waiting for a result…" : "No result recorded").foregroundStyle(Brand.muted)
            }
        }
        .font(Brand.font(12)).textSelection(.enabled)
        .padding(.vertical, 5).padding(.bottom, 5)
    }

    private var fullInputButton: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button(showInput ? "Hide full input" : "Show full input") {
                revealInPlace(reduceMotion: reduceMotion, reading: reading) { showInput.toggle() }
            }.buttonStyle(.borderless).contentTransition(.identity).foregroundStyle(.tint)
            if showInput { fullInput }
        }
        .clipped()
    }

    private var fullInput: some View {
        CodeBlock(
            text: step.input.formatted, language: step.input.text == nil ? "json" : "text",
            title: "Input", previewLines: 8)
    }
}

private struct ToolResultView: View {
    let saved: ToolOutput
    let language: String
    @Environment(WorkspaceStore.self) private var store
    @State private var loaded: ToolOutput?
    @State private var loading = false
    @State private var problem: String?

    var body: some View {
        let output = loaded ?? saved
        let status = output.outcome
        if output.preview != nil {
            HStack(spacing: 8) {
                Label("Partial output", systemImage: "scissors").foregroundStyle(Brand.muted)
                Button(loading ? "Loading…" : "Load full output") { loading = true }
                    .buttonStyle(.borderless).foregroundStyle(.tint).disabled(loading || !store.online)
            }
            .task(id: loading) {
                guard loading, let reference = saved.preview, let session = store.route.id else { return }
                defer { loading = false }
                problem = nil
                do {
                    let full = try await store.backend.fullOutput(session, reference: reference)
                    guard !Task.isCancelled, session == store.route.id else { return }
                    loaded = full
                } catch {
                    if !Task.isCancelled {
                        problem = "Only the saved preview is available. \(error.localizedDescription)"
                    }
                }
            }
            if let problem { Text(problem).foregroundStyle(Brand.warning) }
        }
        if output.text.isEmpty {
            Text(status.map { "\($0) · No output" } ?? "No output")
                .foregroundStyle(output.failed ? Brand.warning : Brand.muted)
        } else {
            CodeBlock(
                text: output.text, language: language,
                title: status.map { "Output · \($0)" } ?? "Output", previewLines: 10,
                partial: output.preview != nil)
        }
    }
}
