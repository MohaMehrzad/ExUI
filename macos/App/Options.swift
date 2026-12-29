import SwiftUI

struct PermissionPicker: View {
    @Environment(WorkspaceStore.self) private var store
    @Binding var mode: String

    var body: some View {
        Picker("Permissions", selection: $mode) {
            ForEach(["default", "dontAsk", "plan", "acceptEdits"], id: \.self) {
                Text(OptionsView.label($0)).tag($0)
            }
            if store.canAllowFullAccess || mode == Launch.fullAccess {
                Divider()
                Text("Full access").tag(Launch.fullAccess).disabled(!store.canAllowFullAccess)
            }
        }
        .accessibilityIdentifier("permissionMode")
    }
}

extension View {
    func fullAccessConfirmation(
        _ presented: Binding<Bool>, scope: String, folder: String?, cancel: @escaping () -> Void,
        allow: @escaping () -> Void
    ) -> some View {
        alert("Allow full access for \(scope)?", isPresented: presented) {
            Button("Cancel", role: .cancel, action: cancel)
            Button("Allow Full Access", role: .destructive, action: allow)
        } message: {
            Text(
                "The agent can run commands, use the network, and edit files outside the project without asking."
                    + (folder.map { "\n\n\($0)" } ?? "\n\nThis applies to the next folder you choose.")
            )
        }
    }
}

struct OptionsView: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var mode: String
    @State private var model: String
    @State private var effort: String
    private let team: Team?
    private let review: SettingsReview
    private let ways: Int
    @State private var error: String?
    @State private var saving = false
    @State private var confirmFullAccess = false

    init(review: SettingsReview) {
        self.review = review
        let initial = review.draft
        _mode = State(initialValue: initial.options.permissionMode)
        _model = State(initialValue: initial.team?.workspace?.model ?? initial.options.model ?? "")
        _effort = State(initialValue: initial.team?.workspace?.effort ?? initial.options.effort ?? "")
        team = initial.team?.directChat == true ? nil : initial.team
        ways = initial.ways
    }

    static func label(_ mode: String) -> String {
        switch mode {
        case "dontAsk": "Read-only"
        case "plan": "Plan mode"
        case "acceptEdits": "No prompts"
        case Launch.fullAccess: "Full access"
        default: "Workspace"
        }
    }

    private var roster: ModelRoster? { store.teams.map { ModelRoster(teams: $0, codex: store.catalog) } }
    private var gpt: [ModelCatalog.Choice] {
        var seen = Set<String>()
        return store.catalog?.models.filter {
            $0.value != "default" && !$0.value.isEmpty && (ways == 1 || $0.id != astraID)
                && seen.insert($0.id).inserted
        } ?? []
    }
    private var other: [ModelCatalog.Choice] {
        ways == 1 ? roster?.models.filter { !$0.id.hasPrefix("gpt-") } ?? [] : []
    }
    private var chosen: ModelCatalog.Choice? {
        if !model.isEmpty { return gpt.first { $0.id == model } }
        return gpt.first { $0.id == store.catalog?.configuredModel } ?? gpt.first { $0.isDefault == true }
    }
    private var astraID: String { store.teams?.astra ?? "gpt-6.3-astra" }
    private var astra: Bool { model == astraID }
    private var isGoogle: Bool { model.hasPrefix("gemini-") || model.hasPrefix("claude-") }
    private var changingMode: Bool { mode != review.draft.options.permissionMode }
    private var permissionsOnly: Bool {
        let initial = review.draft
        return changingMode && model == (initial.team?.workspace?.model ?? initial.options.model ?? "")
            && effort == (initial.team?.workspace?.effort ?? initial.options.effort ?? "")
    }
    private var scope: String {
        if ways > 1 { return "all \(ways) sessions" }
        if review.epoch != nil { return "this session" }
        return review.destination.id == nil ? "the next session" : "the resumed session"
    }
    private var efforts: [String] {
        guard !isGoogle else { return [] }
        let options = chosen?.levels ?? []
        return astra ? ModelRoster.astraEfforts.filter(options.contains) : options
    }
    private var invalid: String? {
        if changingMode && store.conversation?.busy == true {
            return "Wait for this turn to finish before changing permissions."
        }
        if permissionsOnly { return nil }
        guard team == nil else { return nil }
        if isGoogle && roster?.available(model) != true {
            return "This model is unavailable. Check its quota or choose another."
        }
        if !model.isEmpty && !isGoogle && chosen == nil { return "Choose an available model." }
        if astra && !efforts.contains(effort) { return "Astra requires Extra high or above." }
        if !effort.isEmpty && !efforts.contains(effort) {
            return "Choose a supported effort or reset to the default."
        }
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("Session options").brandHeading(23)
                Spacer()
                IconButton(label: "Reload models", icon: "arrow.clockwise") {
                    store.loadModels()
                    store.loadTeams()
                }
            }
            Form {
                Section("Workspace") {
                    PermissionPicker(mode: $mode)
                    Text(permissionDescription).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let team {
                    Section("Agent team") {
                        Text("Workspace model · \(team.workspace?.model ?? "Default")")
                        Text("Use Team in the composer to change the workspace model and specialists.")
                            .foregroundStyle(.secondary)
                    }
                } else {
                    Section(ways > 1 ? "Compare with Codex" : "Model and reasoning") {
                        Picker("Model", selection: $model) {
                            Text("Codex default").tag("")
                            ForEach(gpt) { Text($0.displayName).tag($0.id) }
                            if !other.isEmpty { Divider() }
                            ForEach(other) {
                                Text($0.displayName).tag($0.id).disabled(roster?.available($0.id) != true)
                            }
                            if !model.isEmpty && !(gpt + other).contains(where: { $0.id == model }) {
                                Text(model).tag(model)
                            }
                        }.onChange(of: model) { effort = astra ? efforts.first ?? "" : "" }
                        if !efforts.isEmpty || !effort.isEmpty {
                            EffortPicker(levels: efforts, required: astra, selection: $effort)
                        }
                        if let issue = store.modelIssue { Text(issue).foregroundStyle(.secondary) }
                        if store.catalog == nil && store.modelIssue == nil {
                            ProgressView("Loading models…").controlSize(.small)
                        }
                        if isGoogle {
                            Text(
                                "Antigravity will receive the message, attached images and requested tool results."
                            ).foregroundStyle(.secondary)
                        }
                        if let issue = store.teamIssue ?? store.teams?.google.error, ways == 1 {
                            Text(issue).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }.formStyle(.grouped).scrollContentBackground(.hidden)
            if let invalid, changingMode || (!store.loadingModels && !store.loadingTeams) {
                Text(invalid).foregroundStyle(.orange).font(.callout)
            }
            if let error { Text(error).foregroundStyle(.red).font(.callout) }
            HStack {
                if saving { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Apply") {
                    if mode == Launch.fullAccess && changingMode {
                        confirmFullAccess = true
                    } else {
                        apply(confirmedFullAccess: false)
                    }
                }.keyboardShortcut(.defaultAction)
                    .disabled(
                        invalid != nil || (!permissionsOnly && (store.loadingModels || store.loadingTeams))
                            || !store.online || store.awaitingSnapshot || store.acting)
            }
        }
        .disabled(saving).interactiveDismissDisabled(saving)
        .padding(24).frame(width: 530, height: 470)
        .fullAccessConfirmation(
            $confirmFullAccess, scope: scope, folder: review.folder,
            cancel: { mode = review.draft.options.permissionMode },
            allow: { apply(confirmedFullAccess: true) }
        )
        .onAppear {
            store.loadModels()
            store.loadTeams()
        }
    }

    private var permissionDescription: String {
        switch mode {
        case "dontAsk": "Inspect files without editing them or asking for extra permission."
        case "plan": "Discuss the task and propose a plan before making edits."
        case "acceptEdits": "Edit workspace files. Block operations that require additional permission."
        case Launch.fullAccess:
            "Run commands, use the network, and edit files outside the project without asking."
        default: "Edit project files and ask before going beyond the workspace."
        }
    }

    private func apply(confirmedFullAccess: Bool) {
        guard !saving, invalid == nil else { return }
        let level = effort.isEmpty || isGoogle ? nil : effort
        let options = Launch(permissionMode: mode, model: isGoogle || model.isEmpty ? nil : model, effort: level)
        let selected =
            permissionsOnly
            ? review.draft.team : team ?? (isGoogle || astra ? Team.direct(model, effort: level) : nil)
        var launch = team == nil && !permissionsOnly ? options : review.draft.options
        launch.permissionMode = mode
        error = nil
        saving = true
        Task {
            defer { saving = false }
            do {
                try await store.configure(
                    options: launch, team: selected, reviewing: review, confirmedFullAccess: confirmedFullAccess)
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }
}
