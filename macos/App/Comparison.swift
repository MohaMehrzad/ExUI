import SwiftUI

struct ComparisonList: View {
    @Environment(WorkspaceStore.self) private var store

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Attempts to compare").font(Brand.font(13, .semibold))
                .foregroundStyle(Brand.muted).padding(.horizontal, 12)
            if let problem = store.comparisonsIssue {
                HStack {
                    Text(problem).lineLimit(2)
                    Button("Retry") { store.refreshComparisons() }
                }.font(Brand.font(13)).padding(.horizontal, 12)
            }
            ForEach(store.comparisons) { group in
                Button {
                    store.navigate(.comparison(group.id))
                } label: {
                    HStack(spacing: 10) {
                        Image(systemName: "square.split.2x1")
                        Text(group.prompt).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                        Text(summary(group) + " · " + group.name).font(Brand.font(12)).lineLimit(1)
                        Image(systemName: "arrow.up.right").font(.caption).foregroundStyle(Brand.muted)
                    }.frame(minHeight: 36).padding(.horizontal, 12)
                }.buttonStyle(ActionStyle()).help(group.repo)
            }
        }
    }

    private func summary(_ group: AttemptGroup) -> String {
        switch group.status {
        case "preparing": "Starting"
        case "interrupted": "Interrupted setup"
        default: group.kept == nil ? "\(group.attempts.count) ways" : "Check cleanup"
        }
    }
}

struct ComparisonView: View {
    @Environment(WorkspaceStore.self) private var store
    let id: String
    @State private var group: AttemptGroup?
    @State private var problem: String?
    @State private var confirmation: Confirmation?
    @State private var refresh = 0

    private struct Poll: Equatable {
        let online, acting: Bool
        let request, manual: Int
    }

    private struct Confirmation: Identifiable {
        let id = UUID()
        let reviewed: AttemptGroup
        let title, message, button: String
        let action: ComparisonAction
        var destructive = false
    }

    private var poll: Poll {
        Poll(online: store.online, acting: store.acting, request: store.comparisonRevision, manual: refresh)
    }
    private var canChange: Bool { store.online && !store.acting && store.can("discard") && problem == nil }
    private var busy: Bool {
        group?.attempts.contains { store.status(of: $0.sessionId)?.busy == true } ?? false
    }

    var body: some View {
        GeometryReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let problem {
                        HStack {
                            Text(problem).textSelection(.enabled)
                            Button("Try again") { refresh += 1 }
                        }.padding().card()
                    }
                    if let group {
                        header(group)
                        VStack(alignment: .leading, spacing: 6) {
                            Text("\(group.name) · from \(group.base)")
                                .font(Brand.font(12, .medium)).foregroundStyle(Brand.muted).help(group.repo)
                            Text(group.prompt).textSelection(.enabled).lineLimit(4)
                        }.frame(maxWidth: .infinity, alignment: .leading).padding(15).card(16)
                        guidance(group)
                        if group.status != "preparing" && group.status != "interrupted" {
                            let count = max(1, min(group.attempts.count, Int((proxy.size.width - 32) / 324)))
                            let columns = count == 3 && group.attempts.count == 4 ? 2 : count
                            LazyVGrid(
                                columns: Array(
                                    repeating: GridItem(.flexible(), spacing: 16, alignment: .top),
                                    count: columns), spacing: 16
                            ) {
                                ForEach(group.attempts) { attempt in
                                    AttemptCard(group: group, attempt: attempt, canKeep: canChange && !busy) {
                                        confirmKeep(group, $0)
                                    }
                                }
                            }
                        }
                    } else if problem == nil {
                        ProgressView("Loading attempts…").frame(maxWidth: .infinity)
                    }
                }.padding(.horizontal, 26).padding(.top, 12).padding(.bottom, 24)
            }
        }
        .task(id: poll) {
            guard store.online, !store.acting else { return }
            do {
                while !Task.isCancelled {
                    let latest = try await store.backend.comparison(id)
                    try Task.checkCancellation()
                    group = latest
                    problem = nil
                    guard latest.refreshable else { break }
                    try await Task.sleep(for: .milliseconds(2500))
                }
            } catch { if !Task.isCancelled { problem = error.localizedDescription } }
        }
        .sheet(item: $confirmation) { choice in
            VStack(alignment: .leading, spacing: 16) {
                let changed = group?.stillMatches(choice.reviewed, for: choice.action) != true
                Text(choice.title).brandHeading(22)
                Text(choice.message).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                if changed {
                    Text("The comparison changed. Close this dialog and check the current status.")
                        .foregroundStyle(.orange)
                }
                HStack {
                    Spacer()
                    Button("Cancel") { confirmation = nil }.keyboardShortcut(.cancelAction)
                    Button(choice.button, role: choice.destructive ? .destructive : nil) {
                        confirmation = nil
                        // The revision captured on the first click stays fixed as new previews arrive.
                        store.finishComparison(choice.reviewed, action: choice.action)
                    }.buttonStyle(.borderedProminent).disabled(
                        !canChange || changed || (!choice.destructive && busy)
                    )
                    .accessibilityIdentifier("confirmComparison")
                }
            }.padding(24).frame(width: 460)
        }
    }

    private func header(_ group: AttemptGroup) -> some View {
        HStack(spacing: 10) {
            Text("Trying \(group.attempts.count) ways").font(Brand.font(16, .semibold))
            Spacer()
            if store.acting { ProgressView().controlSize(.small) }
            if group.canDiscard && store.can("discard") {
                Button {
                    confirmation = Confirmation(
                        reviewed: group, title: "Discard all remaining copies?",
                        message:
                            "This stops the attempt sessions and removes their copies, including any later edits. Your original working tree at \(group.repo) is left intact.",
                        button: "Discard all", action: .discard, destructive: true)
                } label: {
                    Label(group.kept == nil ? "Discard all" : "Discard remaining copies", systemImage: "trash")
                }.buttonStyle(.borderless).disabled(!canChange)
            }
        }
    }

    @ViewBuilder private func guidance(_ group: AttemptGroup) -> some View {
        switch group.status {
        case "open":
            if let kept = group.kept {
                if kept > 0 {
                    HStack {
                        Text("Attempt \(kept) was applied. Cleanup is pending.")
                        Button("Retry cleanup") {
                            confirmation = Confirmation(
                                reviewed: group, title: "Remove the remaining copies?",
                                message:
                                    "The patch is already in your working tree. Only retry cleanup of the attempt folders.",
                                button: "Retry cleanup", action: .cleanup(number: kept))
                        }.disabled(!canChange || busy)
                    }
                } else {
                    Text(
                        "Apply is pending or may have been interrupted. Inspect your working tree before discarding the remaining copies."
                    )
                }
            } else {
                Text(
                    "Each attempt runs in its own copy. Review the changes, then choose one to apply to your working tree."
                )
                .foregroundStyle(Brand.muted).font(Brand.font(13))
            }
        case "preparing": ProgressView("Preparing worktrees…")
        case "interrupted":
            Text("Setup was interrupted. Save any work you need from these copies before discarding them.")
            ForEach(group.attempts) { Text($0.worktree).textSelection(.enabled) }
        case "kept":
            Label(
                "You kept attempt \(group.kept ?? 0). Its changes are uncommitted in your working tree.",
                systemImage: "checkmark.circle.fill"
            ).foregroundStyle(Brand.weekly)
        case "discarded": Label("The attempts were discarded.", systemImage: "checkmark.circle")
        default: Text("Unexpected comparison state. Refresh before continuing.")
        }
    }

    private func confirmKeep(_ group: AttemptGroup, _ attempt: Attempt) {
        guard let revision = attempt.revision, group.canChoose, attempt.reviewable, canChange, !busy else {
            return
        }
        confirmation = Confirmation(
            reviewed: group, title: "Keep attempt \(attempt.n)?",
            message:
                "Apply the reviewed patch (+\(attempt.added) −\(attempt.removed)) to \(group.repo) as uncommitted changes. The attempt sessions will stop and their copies will be removed.",
            button: "Keep this one", action: .keep(number: attempt.n, revision: revision))
    }
}

private struct AttemptCard: View {
    @Environment(WorkspaceStore.self) private var store
    let group: AttemptGroup
    let attempt: Attempt
    let canKeep: Bool
    let keep: (Attempt) -> Void
    @State private var expanded = false
    @State private var patch: AttemptDiff?
    @State private var problem: String?
    @State private var retry = 0
    private var open: Bool { group.status == "open" }
    private var matches: Bool { patch != nil && patch?.revision == attempt.revision }
    private var status: String {
        if !open { return group.kept == attempt.n ? "Kept" : "Closed" }
        switch store.status(of: attempt.sessionId)?.state {
        case "starting": return "Starting"
        case "running": return "Working"
        case "stopping": return "Stopping"
        case "awaiting_input": return "Needs you"
        default: return "Done"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Attempt \(attempt.n)").font(Brand.font(15, .semibold))
                Text(attempt.style).foregroundStyle(Brand.muted).lineLimit(1)
                Spacer()
                Text(status).font(Brand.font(12, .medium))
            }
            Divider()
            if !open {
                Text("Cleaned up.").foregroundStyle(Brand.muted)
            } else if group.kept != nil {
                Text("Preview unavailable during cleanup. Save any later edits in this copy before discarding it.")
                Text(attempt.worktree).font(.custom("GeistMono-Regular", size: 12)).textSelection(.enabled)
            } else if let issue = attempt.previewError {
                Text(issue).textSelection(.enabled)
            } else if attempt.files.isEmpty {
                Text("No changes yet.").foregroundStyle(Brand.muted)
            } else {
                HStack {
                    Label(
                        "\(attempt.files.count) \(attempt.files.count == 1 ? "file" : "files")", systemImage: "doc"
                    )
                    stats(attempt.added, attempt.removed)
                }
                ForEach(attempt.files.prefix(12), id: \.path) { file in
                    HStack {
                        Text(file.path).font(.custom("GeistMono-Regular", size: 12)).lineLimit(1)
                            .truncationMode(.middle).help(file.path)
                        Spacer()
                        stats(file.added, file.removed)
                    }
                }
                if attempt.files.count > 12 { Text("And \(attempt.files.count - 12) more").font(.caption) }
                Button(
                    expanded ? "Hide the diff" : "Show the diff",
                    systemImage: expanded ? "chevron.down" : "chevron.right"
                ) {
                    expanded.toggle()
                }.buttonStyle(.borderless).accessibilityIdentifier("showDiff\(attempt.n)")
                if expanded {
                    if let problem {
                        Text(problem).foregroundStyle(.red)
                        Button("Retry preview") { retry += 1 }.disabled(!store.online)
                    } else if matches, let patch {
                        PatchView(diff: patch.diff)
                    } else {
                        ProgressView("Loading diff…")
                    }
                }
            }
            Divider()
            HStack {
                Button("Open its session") { store.navigate(.session(attempt.sessionId)) }.buttonStyle(.borderless)
                Spacer()
                if group.canChoose && store.can("discard") {
                    Button("Keep this one") { keep(attempt) }.buttonStyle(.borderedProminent)
                        .disabled(!canKeep || !attempt.reviewable || (expanded && (!matches || problem != nil)))
                        .accessibilityIdentifier("keepAttempt\(attempt.n)")
                }
            }
        }.padding(17).card(22)
            .task(
                id: open && expanded && store.online
                    ? "\(attempt.revision ?? "")-\(retry)-\(store.comparisonRevision)" : nil
            ) {
                patch = nil
                problem = nil
                guard open, expanded, attempt.reviewable, store.online else { return }
                do {
                    let result = try await store.backend.diff(group.id, number: attempt.n)
                    try Task.checkCancellation()
                    if result.revision == attempt.revision {
                        patch = result
                    } else {
                        problem = "The changes moved. Refresh the preview."
                    }
                } catch { if !Task.isCancelled { problem = error.localizedDescription } }
            }
    }

    private func stats(_ plus: Int, _ minus: Int) -> some View {
        HStack(spacing: 5) {
            Text("+\(plus)").foregroundStyle(Brand.weekly)
            Text("−\(minus)").foregroundStyle(.red)
        }.font(.custom("GeistMono-Regular", size: 12))
    }
}

private struct PatchView: View {
    @AppStorage("codeSize") private var codeSize = 13
    let diff: String

    var body: some View {
        let lines = diff.split(separator: "\n", omittingEmptySubsequences: false)
        ScrollView([.vertical, .horizontal]) {
            LazyVStack(alignment: .leading, spacing: 4) {
                ForEach(lines.indices, id: \.self) { i in
                    let line = lines[i]
                    Text(verbatim: String(line)).foregroundStyle(color(line)).fixedSize().textSelection(.enabled)
                }
            }.font(.custom("GeistMono-Regular", size: CGFloat(codeSize))).padding(10)
        }.frame(height: min(340, max(75, CGFloat(lines.count) * CGFloat(codeSize + 9) + 20)))
            .background(.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 12))
    }

    private func color(_ line: Substring) -> Color {
        switch line.first {
        case "+": Brand.weekly
        case "-": .red
        case "@": Brand.gauge
        default: .primary
        }
    }
}
