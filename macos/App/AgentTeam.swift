import SwiftUI

struct AgentTeamEditor: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var selection: TeamSelection
    @State private var error: String?
    @State private var saving = false
    @State private var directory = false
    @State private var managingMemory = false
    private let review: SettingsReview
    private var initial: Draft { review.draft }

    init(review: SettingsReview) {
        self.review = review
        _selection = State(initialValue: TeamSelection(draft: review.draft))
    }

    private var roster: ModelRoster? {
        store.teams.map { ModelRoster(teams: $0, codex: store.catalog) }
    }
    private var loading: Bool { store.loadingModels || store.loadingTeams }
    private var active: Bool { initial.team != nil && initial.team?.directChat != true }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Agent team").brandHeading(22)
                Spacer()
                if let project = review.folder, store.can("configure"),
                    store.folders.contains(where: { $0.path == project && $0.trusted && $0.exists })
                {
                    Button("Manage memory", systemImage: "note.text") { managingMemory = true }
                        .buttonStyle(.glass).accessibilityIdentifier("teamMemory")
                        .disabled(!store.online || store.folder != project)
                }
                IconButton(label: "Close team editor", icon: "xmark", size: 14) { dismiss() }
            }.padding(.horizontal, 22)
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Text("Choose a lead and specialists for this chat. Change them between messages.")
                        .foregroundStyle(Brand.muted)
                    if let roster {
                        leads(roster)
                        Divider()
                        specialists(roster)
                        DisclosureGroup {
                            VStack(alignment: .leading, spacing: 12) {
                                Stepper("Up to \(selection.calls) calls", value: $selection.calls, in: 6...32)
                                Text(
                                    "The limit covers planning, specialists and the final review. Allow at least two calls beyond the specialist count."
                                )
                                .foregroundStyle(Brand.muted)
                            }.padding(.top, 10)
                        } label: {
                            HStack {
                                Text("Call limits and results").fontWeight(.medium)
                                Spacer()
                                Text("Up to \(selection.calls) calls").foregroundStyle(Brand.muted)
                            }
                        }.padding(12).card(14)
                        Divider()
                        workspace(roster)
                        Divider()
                        Text("Project sharing").fontWeight(.semibold)
                        Toggle("Include text from @mentioned files", isOn: $selection.shareMentions)
                        Toggle(
                            "Share change excerpts and command exit status for review",
                            isOn: $selection.shareChanges)
                    } else if loading {
                        ProgressView("Discovering models…").controlSize(.small)
                    } else {
                        Text(store.teamIssue ?? "Models are unavailable.").foregroundStyle(.secondary)
                        Button("Reload models", action: refresh)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 22).padding(.bottom, 6)
            }.scrollBounceBehavior(.basedOnSize)
            VStack(alignment: .leading, spacing: 10) {
                Divider()
                if let issue = error ?? validation {
                    Label(issue, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                }
                Text(
                    "Codex and Antigravity may both receive your prompt, last team summary, reports and workspace reply."
                )
                .foregroundStyle(Brand.muted).fixedSize(horizontal: false, vertical: true)
                HStack {
                    if active {
                        Button("Turn off team") { save(initial.previousDirect) }
                            .help("Return to the session’s solo settings")
                    }
                    Spacer()
                    Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                    Button("Use team") {
                        if let roster { save(selection.team(for: roster)) }
                    }.keyboardShortcut(.defaultAction).buttonStyle(.glassProminent)
                        .disabled(validation != nil || loading || roster == nil || !store.online)
                }.controlSize(.large)
            }.font(Brand.font(13)).padding(.horizontal, 22)
        }
        .font(Brand.font(14)).padding(.vertical, 18)
        .frame(width: 596, height: min(836, (NSScreen.main?.visibleFrame.height ?? 900) - 84))
        .disabled(saving).interactiveDismissDisabled(saving)
        .onAppear(perform: refresh)
        .sheet(isPresented: $directory) {
            RoleDirectory(selected: $selection.roles, limit: selection.limit)
        }
        .sheet(isPresented: $managingMemory) {
            if let project = review.folder { ProjectMemoryView(project: project).id(project) }
        }
    }

    private var validation: String? {
        guard !loading, let roster else { return nil }
        return roster.issue(selection.team(for: roster), manual: selection.manual)
    }

    private func refresh() {
        error = nil
        store.loadModels()
        store.loadTeams()
    }

    private func save(_ team: Team?) {
        saving = true
        Task {
            defer { saving = false }
            do {
                try await store.configure(options: initial.options, team: team, reviewing: review)
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }

    private func leads(_ roster: ModelRoster) -> some View {
        let google = roster.teams.google
        return VStack(alignment: .leading, spacing: 9) {
            Text("Team lead").fontWeight(.semibold)
            HStack(spacing: 10) {
                lead("neon", title: "Neon XHigh", provider: "Google", roster: roster)
                lead("astra", title: "Astra 6.3", provider: "ChatGPT", roster: roster)
            }
            HStack {
                let counts = ["GPT", "Gemini", "Claude"].map { family in
                    "\(roster.models.filter { $0.id.hasPrefix(family.lowercased() + "-") }.count) \(family)"
                }
                Text(counts.joined(separator: " · ")).foregroundStyle(Brand.muted)
                Spacer()
                if loading { ProgressView().controlSize(.small) }
                IconButton(label: "Reload team models", icon: "arrow.clockwise", size: 14, action: refresh)
            }
            if let message = google.error ?? store.modelIssue {
                Text(message).foregroundStyle(Brand.muted)
            }
            if google.installed {
                quota("Gemini", google.limits)
                quota("Claude", google.claudeLimits)
            }
        }.font(Brand.font(13))
    }

    private func quota(_ name: String, _ limits: [TeamCatalog.Quota]) -> some View {
        let value = limits.map { "\($0.name) \($0.remaining)%" }.joined(separator: " · ")
        return Text(limits.isEmpty ? "\(name) quota unavailable" : "\(name) remaining · \(value)")
            .foregroundStyle(Brand.muted).font(Brand.font(12))
    }

    private func lead(_ id: String, title: String, provider: String, roster: ModelRoster) -> some View {
        let selected = id == selection.lead
        let ready = roster.leadAvailable(id)
        return Button {
            selection.chooseLead(id, roster: roster)
        } label: {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 5) {
                    Text(title).font(Brand.font(15, .semibold))
                    Text(ready ? "\(provider) · Extra high" : "\(provider) · Unavailable")
                        .font(Brand.font(12)).foregroundStyle(Brand.muted)
                }
                Spacer()
                if selected { Image(systemName: "checkmark").foregroundStyle(.tint).fontWeight(.bold) }
            }.padding(13).contentShape(Rectangle())
                .background(
                    selected ? Color.accentColor.opacity(0.09) : .clear, in: RoundedRectangle(cornerRadius: 15)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 15).strokeBorder(
                        selected ? Color.accentColor : Color.primary.opacity(0.14)))
        }.buttonStyle(.plain)
            .accessibilityAddTraits(selected ? .isSelected : [])
            .disabled(!ready && (id != "neon" || selection.manual || !roster.leadAvailable("astra")))
    }

    @ViewBuilder private func specialists(_ roster: ModelRoster) -> some View {
        HStack {
            Text("Specialists").fontWeight(.semibold)
            Spacer()
            Picker("Assignment", selection: $selection.manual) {
                Text("Automatic").tag(false)
                Text("Choose models").tag(true)
            }.labelsHidden().pickerStyle(.segmented).frame(width: 258)
        }
        if selection.manual {
            Text("Only the selected models get assignments. Choose up to \(roster.maxWorkers).")
                .foregroundStyle(Brand.muted)
            ForEach(roster.models.filter { $0.id != roster.leadID(selection.lead) }) { model in
                specialist(model, roster: roster)
            }
            ForEach(selection.workers.filter { !roster.models.map(\.id).contains($0) }, id: \.self) { id in
                Button("Remove unavailable model · \(id)") { selection.toggle(id, limit: roster.maxWorkers) }
            }
        } else {
            Text(
                "The lead chooses specialists for each task. Astra 6.3 is reserved for lead or executor. GPT models share your Codex allowance."
            )
            .foregroundStyle(Brand.muted).fixedSize(horizontal: false, vertical: true)
            HStack {
                Text("Maximum specialists")
                Spacer()
                Picker("Maximum specialists", selection: $selection.limit) {
                    ForEach(1...roster.maxWorkers, id: \.self) { Text("\($0)").tag($0) }
                }.labelsHidden().frame(width: 78)
            }
            HStack {
                Text(
                    selection.roles.isEmpty ? "Roles chosen by the lead" : selection.roles.joined(separator: ", "))
                Spacer()
                Button("Role directory") { directory = true }.buttonStyle(.glass).controlSize(.large)
            }
            if selection.lead == "neon" {
                Toggle("Allow Astra 6.3 XHigh to lead if Neon is unavailable", isOn: $selection.fallback)
                    .disabled(
                        !selection.fallback
                            && (!roster.leadAvailable("astra") || !roster.canAssignAutomatically("neon")))
            }
        }
    }

    private func specialist(_ model: ModelCatalog.Choice, roster: ModelRoster) -> some View {
        let selected = selection.workers.contains(model.id)
        let available = roster.specialistAvailable(model.id)
        let levels = roster.specialistLevels(model.id)
        return HStack {
            Toggle(
                model.displayName,
                isOn: Binding(
                    get: { selected },
                    set: { _ in
                        selection.toggle(model.id, limit: roster.maxWorkers)
                    })
            ).disabled(!selected && (!available || selection.workers.count >= roster.maxWorkers))
            Spacer()
            if !available { Text("Unavailable").foregroundStyle(.secondary) }
            if selected && !levels.isEmpty {
                EffortPicker(
                    levels: levels,
                    selection: Binding(
                        get: { selection.efforts[model.id] ?? "" },
                        set: { selection.efforts[model.id] = $0.isEmpty ? nil : $0 }))
            }
        }
    }

    @ViewBuilder private func workspace(_ roster: ModelRoster) -> some View {
        let current = selection.executor ?? Team.Executor(model: roster.teams.neon)
        Text("Workspace executor").fontWeight(.semibold)
        HStack {
            Picker(
                "Workspace model",
                selection: Binding(
                    get: { current.model },
                    set: { id in
                        let levels = roster.levels(id)
                        let effort =
                            id == roster.teams.astra ? levels.first : (levels.contains("medium") ? "medium" : nil)
                        selection.executor = Team.Executor(model: id, effort: effort)
                    })
            ) {
                ForEach(roster.models) { model in
                    Text(model.displayName).tag(model.id).disabled(!roster.available(model.id))
                }
                if !roster.models.contains(where: { $0.id == current.model }) {
                    Text("\(current.model) · unavailable").tag(current.model)
                }
            }.labelsHidden()
            if !roster.levels(current.model).isEmpty {
                EffortPicker(
                    levels: roster.levels(current.model), required: current.model == roster.teams.astra,
                    selection: Binding(
                        get: { current.effort ?? "" },
                        set: { level in
                            selection.executor = Team.Executor(
                                model: current.model, effort: level.isEmpty ? nil : level)
                        }))
            }
        }
        Text("This model works in your project under the permissions in Options.").foregroundStyle(Brand.muted)
    }
}

struct EffortPicker: View {
    let levels: [String]
    var required = false
    @Binding var selection: String
    var body: some View {
        Picker("Reasoning effort", selection: $selection) {
            if !required { Text("Default").tag("") }
            if !levels.contains(selection) && (!selection.isEmpty || required) {
                Text("Unavailable").tag(selection).disabled(true)
            }
            ForEach(levels, id: \.self) { Text($0 == "xhigh" ? "Extra high" : $0.capitalized).tag($0) }
        }.frame(maxWidth: 250)
    }
}

private struct RoleDirectory: View {
    @Environment(\.dismiss) private var dismiss
    @Binding var selected: [String]
    let limit: Int
    @State private var pending: [String] = []
    @State private var query = ""
    private var matches: [SpecialistRole] {
        if query.isEmpty { return SpecialistRole.directory }
        return SpecialistRole.directory.filter {
            "\($0.id) \($0.department) \($0.title) \($0.subject)".localizedStandardContains(query)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Role directory").brandHeading(22)
                Spacer()
                Text("\(pending.count) of \(limit) selected").foregroundStyle(Brand.muted)
            }
            TextField("Search 1,000 roles", text: $query)
                .textFieldStyle(.roundedBorder).accessibilityIdentifier("roleSearch")
            List(matches) { role in
                let chosen = pending.contains(role.id)
                Toggle(
                    isOn: Binding(
                        get: { chosen },
                        set: { adding in
                            if adding && pending.count < limit {
                                pending.append(role.id)
                            } else {
                                pending.removeAll { $0 == role.id }
                            }
                        })
                ) {
                    HStack {
                        Text(role.id).font(.system(.caption, design: .monospaced))
                        Text("\(role.department) · \(role.title)").fontWeight(.medium)
                        Spacer()
                        Text(role.subject).foregroundStyle(.secondary)
                    }.padding(.vertical, 5)
                }.disabled(!chosen && pending.count >= limit)
                    .accessibilityIdentifier("role-\(role.id)")
            }.overlay {
                if matches.isEmpty { ContentUnavailableView.search(text: query) }
            }
            HStack {
                Button("Clear selection") { pending = [] }.disabled(pending.isEmpty)
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Use roles") {
                    selected = pending
                    dismiss()
                }.keyboardShortcut(.defaultAction)
                    .disabled(pending.count > limit)
            }
        }
        .onAppear { pending = selected }
        .padding(22).frame(width: 584, height: min(600, (NSScreen.main?.visibleFrame.height ?? 810) - 90))
    }
}
