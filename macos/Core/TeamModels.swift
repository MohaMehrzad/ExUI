import Foundation

/// Edits are local until Use Team. Only fields belonging to the selected assignment mode go on the wire.
struct TeamSelection {
    var lead: String
    var manual: Bool
    var limit: Int
    var workers: [String]
    var roles: [String]
    var efforts: [String: String]
    var calls: Int
    var fallback: Bool
    var shareMentions: Bool
    var shareChanges: Bool
    var executor: Team.Executor?

    init(draft: Draft) {
        let previous = draft.team?.directChat == true ? nil : draft.team
        lead = previous?.lead ?? "neon"
        workers = previous?.workers ?? []
        manual = !workers.isEmpty
        limit = previous?.limit ?? 6
        roles = previous?.roleIds ?? []
        efforts = previous?.efforts ?? [:]
        calls = previous?.maxCalls ?? 16
        fallback = previous?.fallback == true
        shareMentions = previous?.shareMentions == true
        shareChanges = previous?.shareChanges == true
        executor = draft.team?.workspace
    }

    func team(for roster: ModelRoster) -> Team {
        let selected = manual ? workers : []
        let overrides = efforts.filter { selected.contains($0.key) }
        return Team(
            lead: lead, limit: manual ? selected.count : limit, workers: selected,
            shareMentions: shareMentions, efforts: overrides.isEmpty ? nil : overrides,
            fallback: !manual && lead == "neon" && fallback ? true : nil,
            shareChanges: shareChanges ? true : nil, maxCalls: calls,
            roleIds: manual || roles.isEmpty ? nil : roles,
            workspace: executor ?? Team.Executor(model: roster.teams.neon))
    }

    mutating func chooseLead(_ choice: String, roster: ModelRoster) {
        guard lead != choice else { return }
        let promoted = roster.leadID(choice)
        if let index = workers.firstIndex(of: promoted) {
            workers[index] = roster.leadID(lead)
            efforts.removeValue(forKey: promoted)
        }
        lead = choice
        fallback = false
    }

    mutating func toggle(_ id: String, limit: Int) {
        if workers.contains(id) {
            workers.removeAll { $0 == id }
            efforts.removeValue(forKey: id)
        } else if workers.count < limit {
            workers.append(id)
        }
    }
}

struct ModelRoster: Sendable {
    static let astraEfforts = ["xhigh", "max", "ultra", "persistent"]
    let teams: TeamCatalog
    let models: [ModelCatalog.Choice]
    var maxWorkers: Int { min(6, max(1, teams.maxWorkers)) }

    init(teams: TeamCatalog, codex: ModelCatalog?) {
        self.teams = teams
        var seen = Set<String>()
        let gpt = (codex?.models ?? []).filter { $0.id.hasPrefix("gpt-") }
        let agy = teams.google.models.filter { !$0.id.hasPrefix("gpt-") }
        models = (gpt + agy).filter { $0.direct && seen.insert($0.value).inserted }
    }

    func levels(_ id: String) -> [String] {
        let choices = specialistLevels(id)
        return id == teams.astra ? Self.astraEfforts.filter(choices.contains) : choices
    }

    func specialistLevels(_ id: String) -> [String] {
        models.first { $0.id == id }?.levels ?? []
    }

    func specialistAvailable(_ id: String) -> Bool {
        id == teams.astra ? models.contains(where: { $0.id == id }) : available(id)
    }

    func available(_ id: String) -> Bool {
        guard models.contains(where: { $0.id == id }) else { return false }
        if id.hasPrefix("gpt-") { return id != teams.astra || !levels(id).isEmpty }
        let limits = id.hasPrefix("claude-") ? teams.google.claudeLimits : teams.google.limits
        return teams.google.installed && teams.google.error == nil
            && !limits.contains(where: { $0.remaining == 0 })
    }

    func leadID(_ lead: String) -> String { lead == "neon" ? teams.neon : teams.astra }

    func leadAvailable(_ lead: String) -> Bool {
        let id = leadID(lead)
        return available(id) && (lead == "neon" || levels(id).contains("xhigh"))
    }

    func canAssignAutomatically(_ lead: String) -> Bool {
        let neon = teams.neon.replacing(/-(?:low|medium|high|xhigh)$/, with: "")
        return models.contains { model in
            let family = model.id.replacing(/-(?:low|medium|high|xhigh)$/, with: "")
            return available(model.id) && model.id != teams.astra && (lead != "neon" || family != neon)
        }
    }

    func issue(_ team: Team, manual: Bool) -> String? {
        guard ["neon", "astra"].contains(team.lead) else { return "Choose a team lead." }
        let fallback = team.fallback == true
        let leader = leadID(team.lead)
        if fallback
            && (team.lead != "neon" || manual || !leadAvailable("astra") || !canAssignAutomatically("neon"))
        {
            return "Fallback requires automatic assignment, Astra Extra high and another specialist."
        }
        if teams.google.error != nil && !fallback {
            return "Antigravity discovery failed. Reload models or enable automatic Neon fallback to Astra."
        }
        if !leadAvailable(team.lead) && !fallback {
            return "This lead is unavailable. Choose another lead or reload models."
        }
        guard let executor = team.workspace, available(executor.model) else {
            return "Choose an available workspace model."
        }
        if executor.model == teams.astra && executor.effort == nil { return "Astra requires Extra high or above." }
        if let level = executor.effort, !levels(executor.model).contains(level) {
            return "Choose an available executor effort."
        }
        guard (1...maxWorkers).contains(team.limit) else {
            return "Choose between 1 and \(maxWorkers) specialists."
        }
        guard (max(6, team.limit + 2)...32).contains(team.maxCalls ?? 16) else {
            return "Increase the call limit or reduce the specialist count."
        }
        if manual {
            if team.workers.isEmpty || team.workers.count > team.limit
                || Set(team.workers).count != team.workers.count
            {
                return "Choose different specialist models within the limit."
            }
            if team.roleIds?.isEmpty == false { return "Choose roles or models separately." }
            if team.workers.contains(leader) { return "Choose a different specialist from the lead." }
            if !team.workers.allSatisfy(specialistAvailable) { return "Replace unavailable specialist models." }
            if team.efforts?.contains(where: {
                !$0.key.hasPrefix("gpt-") || !team.workers.contains($0.key)
                    || !specialistLevels($0.key).contains($0.value)
            }) == true {
                return "Choose an available effort for each specialist."
            }
        } else {
            let roles = team.roleIds ?? []
            if roles.count > team.limit { return "Increase the specialist limit or remove roles." }
            if Set(roles).count != roles.count || !roles.allSatisfy(SpecialistRole.ids.contains) {
                return "Choose distinct roles from the directory."
            }
            if !team.workers.isEmpty || team.efforts?.isEmpty == false {
                return "Choose automatic assignment or specific models."
            }
            if !canAssignAutomatically(team.lead) { return "No specialists are available for this lead." }
        }
        return nil
    }
}

/// Matches the stable IDs in crates/cui-engine/src/team/workforce.rs.
struct SpecialistRole: Identifiable, Sendable {
    let id, department, title, subject: String
    static let departments = [
        "Architecture", "Engineering", "Product design", "Quality", "Research",
        "Operations", "Documentation", "Data", "Privacy", "Reliability",
    ]
    static let ids = Set(directory.map(\.id))
    static let directory: [Self] = {
        let skills = [
            "Analyst", "Planner", "Designer", "Implementer", "Reviewer", "Tester", "Editor",
            "Investigator", "Coordinator", "Verifier",
        ]
        let subjects = [
            "Requirements", "Project context", "Dependencies", "Approvals", "Reporting",
            "User experience", "Evidence quality", "Integration", "Failure recovery", "Cost controls",
        ]
        return (0..<1000).map { index in
            let skill = (index / 10) % 10
            return SpecialistRole(
                id: String(format: "R%04d", index + 1),
                department: departments[index % 10], title: skills[skill],
                subject: subjects[(skill + index / 100) % 10])
        }
    }()
}
