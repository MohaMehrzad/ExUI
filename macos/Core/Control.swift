import Foundation

enum ControlPane: String, CaseIterable, Identifiable, Sendable {
    case overview = "Overview"
    case models = "Model & behavior"
    case permissions = "Permissions"
    case memory = "Memory"
    case mcp = "MCP servers"
    case plugins = "Plugins"
    case agents = "Agents"
    case skills = "Skills"
    case hooks = "Hooks"
    case usage = "Usage"
    case background = "Background"
    case account = "Account"
    case devices = "Devices"
    case appearance = "Appearance"
    case advanced = "Advanced"

    var id: Self { self }

    var group: String {
        switch self {
        case .overview: ""
        case .models, .permissions, .memory: "Codex"
        case .mcp, .plugins, .agents, .skills, .hooks: "Extend"
        case .usage, .background: "Run"
        case .account, .devices, .appearance, .advanced: "App"
        }
    }

    var scoped: Bool {
        switch self {
        case .models, .permissions, .memory, .mcp, .agents, .skills, .hooks: true
        default: false
        }
    }

    func matches(_ filter: String, mayConfigure: Bool) -> Bool {
        guard mayConfigure || [.overview, .usage, .background, .devices, .appearance].contains(self) else {
            return false
        }
        let keywords =
            switch self {
            case .overview: "status version folder"
            case .models: "reasoning effort gpt default"
            case .permissions: "sandbox trusted folder approval mode access"
            case .memory: "AGENTS.md instructions rules"
            case .mcp: "tools connectors"
            case .plugins: "extensions installed"
            case .agents: "team executor specialists"
            case .skills: "workflows slash commands"
            case .hooks: "events automation"
            case .usage: "limits tokens plan history"
            case .background: "sessions running"
            case .account: "login subscription plan"
            case .devices: "remote phone computer"
            case .appearance: "theme dark light glass solid transparency width size font spacing density code"
            case .advanced: "diagnostics health doctor checks"
            }
        let subject = "\(group) \(rawValue) \(keywords)"
        return filter.split(whereSeparator: \.isWhitespace).allSatisfy {
            subject.localizedStandardContains(String($0))
        }
    }
}

struct ControlPage: Sendable {
    struct Entry: Sendable {
        let title: String
        var value: String = ""
        var detail: String = ""
        var resource: String?
        var session: String?
    }
    var entries: [Entry]
    var empty = "No entries reported."
    var notice: String?
}

struct ControlResource: Decodable, Sendable, Identifiable {
    let path, name, source: String
    let description: String?
    let exists, readOnly: Bool
    var id: String { path }
}

struct ResourceText: Decodable, Sendable {
    let path, content: String
    let exists: Bool
}

struct GitStatus: Decodable, Sendable {
    let isRepo: Bool
    let branch: String?
    let changed: Int
}

struct FileSuggestion: Decodable, Identifiable, Sendable {
    let path: String
    let isDir: Bool
    var id: String { path }
}

extension Backend {
    func gitStatus(_ folder: String) async throws -> GitStatus {
        try await read("git/status", query: [.init(name: "path", value: folder)])
    }

    func suggestions(_ query: String, in folder: String) async throws -> [FileSuggestion] {
        let values: [FileSuggestion] = try await read(
            "fs/suggest",
            query: [
                .init(name: "cwd", value: folder), .init(name: "q", value: query),
            ])
        var paths = Set<String>()
        return values.filter {
            !$0.path.isEmpty && !$0.path.hasPrefix("/") && !$0.path.split(separator: "/").contains("..")
                && !$0.path.contains(where: \.isNewline) && paths.insert($0.path).inserted
        }
    }

    func resource(_ path: String) async throws -> ResourceText {
        let result: ResourceText = try await read(
            "control/resources/item", query: [.init(name: "path", value: path)])
        guard result.path == path && result.exists else {
            throw BackendError.invalid("This file has changed. Reload the list.")
        }
        return result
    }

    func controlPage(_ pane: ControlPane, project: String?) async throws -> ControlPage {
        typealias Row = ControlPage.Entry
        let query = pane.scoped ? (project.map { [URLQueryItem(name: "project", value: $0)] } ?? []) : []
        switch pane {
        case .appearance, .overview:
            return ControlPage(entries: [])
        case .models:
            let list = try await models(project: project)
            return ControlPage(
                entries: list.models.map { model in
                    let active =
                        model.id == list.configuredModel
                        || (list.configuredModel == nil && model.isDefault == true)
                    return Row(
                        title: model.displayName, value: active ? "Default" : "",
                        detail: ([model.id] + model.levels).joined(separator: " · "))
                }, empty: "No Codex models available. Open Options to check direct Antigravity models.")
        case .permissions:
            let result: JSON = try await read("control/permissions", query: query)
            let state = result["state"]
            guard case .object = state else { throw BackendError.invalidResponse }
            return ControlPage(entries: [
                Row(
                    title: "Approval policy",
                    value: state["approvalPolicy"].text
                        ?? (state["approvalPolicy"] == .null ? "Default" : "Custom")),
                Row(title: "Sandbox mode", value: state["sandboxMode"].text ?? "Default"),
            ])
        case .agents, .memory, .skills:
            struct Resources: Decodable { let items: [ControlResource] }
            let kind = pane == .agents ? "agent" : pane == .skills ? "skill" : "memory"
            let resources: Resources = try await read(
                "control/resources", query: query + [.init(name: "kind", value: kind)])
            return ControlPage(
                entries: resources.items.filter(\.exists).map { file in
                    Row(
                        title: file.name, value: file.source.capitalized,
                        detail: file.description ?? file.path, resource: file.path)
                }, empty: "No \(kind) files found for this scope.")
        case .mcp:
            struct Server: Decodable {
                let name, status: String
                let scope, transport: String?
                let toolCount: Int
            }
            struct Servers: Decodable { let servers: [Server] }
            let list: Servers = try await read("control/mcp", query: query)
            return ControlPage(
                entries: list.servers.map { server in
                    Row(
                        title: server.name, value: server.status.capitalized,
                        detail: [server.scope, server.transport, "\(server.toolCount) tools"].compactMap { $0 }
                            .joined(separator: " · "))
                }, empty: "No MCP servers registered.")
        case .plugins:
            struct Plugin: Decodable {
                let id: String
                let name, version, description: String?
                let enabled: Bool?
            }
            struct Plugins: Decodable { let installed: [Plugin] }
            let list: Plugins = try await read("control/plugins")
            return ControlPage(
                entries: list.installed.map { plugin in
                    Row(
                        title: plugin.name ?? plugin.id,
                        value: plugin.enabled.map { $0 ? "Enabled" : "Disabled" } ?? "",
                        detail: [plugin.version, plugin.description].compactMap { $0 }.joined(separator: " · "))
                }, empty: "No installed plugins.")
        case .hooks:
            struct Hooks: Decodable {
                let hooks: [JSON]
                let errors, warnings: [JSON]?
            }
            let list: Hooks = try await read("control/hooks", query: query)
            let issues = (list.errors?.count ?? 0) + (list.warnings?.count ?? 0)
            return ControlPage(
                entries: list.hooks.map { hook in
                    Row(
                        title: hook["event"].text ?? "Hook",
                        value: hook["enabled"] == .bool(false) ? "Disabled" : hook["trustStatus"].text ?? "",
                        detail: [hook["type"], hook["matcher"], hook["source"]].compactMap(\.text).filter {
                            !$0.isEmpty
                        }.joined(separator: " · "))
                }, empty: "No hooks configured.",
                notice: issues > 0
                    ? "Codex reported \(issues) hook issues. Check the browser client for details." : nil)
        case .usage:
            struct Daily: Decodable {
                let key: String
                let sessions, tokens: Int
            }
            struct History: Decodable { let rows: [Daily] }
            let history: History = try await read(
                "control/usage/history", query: [.init(name: "by", value: "day")])
            return ControlPage(
                entries: history.rows.sorted { $0.key > $1.key }.prefix(30).map {
                    Row(title: $0.key, value: "\($0.tokens.formatted()) tokens", detail: "\($0.sessions) sessions")
                }, empty: "No indexed usage history.")
        case .background:
            struct Running: Decodable {
                let sessionId, cwd, kind: String
                let name, state, status: String?
            }
            let sessions: [Running] = try await read("control/background")
            return ControlPage(
                entries: sessions.map { session in
                    Row(
                        title: session.name?.isEmpty == false ? session.name ?? "New session" : "New session",
                        value: (session.state ?? session.status ?? session.kind).capitalized, detail: session.cwd,
                        session: session.sessionId)
                }, empty: "No background sessions.")
        case .account:
            struct Account: Decodable {
                let loggedIn: Bool
                let authMethod, planTier: String?
            }
            let account: Account = try await read("control/account")
            var entries = [Row(title: "Codex", value: account.loggedIn ? "Signed in" : "Signed out")]
            if let method = account.authMethod { entries.append(Row(title: "Sign-in method", value: method)) }
            if let plan = account.planTier { entries.append(Row(title: "Plan", value: plan.capitalized)) }
            return ControlPage(entries: entries)
        case .devices:
            struct Device: Decodable {
                let name: String
                let remote: Bool
                let lastSeenAt: Int64
            }
            let devices: [Device] = try await read("devices")
            return ControlPage(
                entries: devices.map { device in
                    let lastSeen = Date(timeIntervalSince1970: Double(device.lastSeenAt) / 1000)
                    return Row(
                        title: device.name, value: device.remote ? "Remote" : "Local",
                        detail: "Last seen \(lastSeen.formatted())")
                }, empty: "No connected devices.")
        case .advanced:
            struct Check: Decodable {
                let ok: Bool
                let title, detail: String
            }
            struct Health: Decodable { let checks: [Check] }
            let report: Health = try await read("system/doctor")
            return ControlPage(
                entries: report.checks.map {
                    Row(title: $0.title, value: $0.ok ? "OK" : "Check", detail: $0.detail)
                })
        }
    }
}
