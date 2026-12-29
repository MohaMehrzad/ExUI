import SwiftUI

struct TeamReport: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    let review: TeamReview
    let sessionID: String
    let original: String?
    @State private var issue: String?
    @State private var saving = false
    @State private var expanded = Set<Int>()
    private var warningColor: Color {
        scheme == .dark ? .orange : Color(red: 0.62, green: 0.27, blue: 0.01)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Team report").brandHeading(22)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction).disabled(saving)
            }
            HStack {
                Label(review.lead, systemImage: "person.3").font(Brand.font(14, .semibold))
                Text(review.phase).foregroundStyle(review.warnings.isEmpty ? Color.secondary : warningColor)
                Spacer()
                Text(review.progress).foregroundStyle(Brand.muted)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    warnings
                    if let answer = review.answer {
                        Text("Lead answer").font(Brand.font(14, .semibold))
                        Text(answer).textSelection(.enabled)
                    }
                    details
                    if !review.assignments.isEmpty {
                        Text("Specialists").font(Brand.font(15, .semibold))
                        ForEach(review.assignments.indices, id: \.self) { i in
                            assignment(review.assignments[i], index: i)
                        }
                    }
                    if let issue { Text(issue).foregroundStyle(.red).textSelection(.enabled) }
                    timeline
                    if let original, !original.isEmpty, let answer = review.answer, answer != original {
                        DisclosureGroup("Original workspace answer") {
                            Text(original).textSelection(.enabled).padding(.vertical, 8)
                        }.padding(12).card(14)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).padding(.trailing, 8)
            }.accessibilityIdentifier("teamReportContents")
        }
        .padding(22).frame(width: 640, height: 540)
        .font(Brand.font(13)).interactiveDismissDisabled(saving)
    }

    @ViewBuilder private var warnings: some View {
        ForEach(review.warnings.indices, id: \.self) { i in
            Label(review.warnings[i], systemImage: "exclamationmark.triangle")
                .foregroundStyle(warningColor).textSelection(.enabled)
        }
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 9) {
            if let executor = review.run["executor"].text {
                LabeledContent("Workspace executor", value: executor)
            }
            if let requested = review.run["requestedLead"].text,
                review.run["options"]["lead"].text != requested
            {
                LabeledContent("Requested lead", value: requested.capitalized)
            }
            if !review.memory.isEmpty {
                Label("Project memory", systemImage: "note.text")
                Text(review.memory.joined(separator: "\n")).textSelection(.enabled)
            }
            if !review.files.isEmpty {
                Label("Shared files", systemImage: "doc.on.doc")
                Text(review.files.joined(separator: "\n")).textSelection(.enabled)
                    .font(.custom("GeistMono-Regular", size: 12))
            } else if review.run["options"]["shareMentions"] == .bool(true) {
                Text("No mentioned files were shared.").foregroundStyle(.secondary)
            }
            if let plan = review.run["plan"].text, !plan.isEmpty {
                DisclosureGroup("Team plan") { Text(plan).textSelection(.enabled).padding(.top, 6) }
            }
        }.padding(12).card(14)
    }

    private func assignment(_ agent: JSON, index: Int) -> some View {
        let open = expanded.contains(index)
        return VStack(alignment: .leading, spacing: 5) {
            Button {
                if open { expanded.remove(index) } else { expanded.insert(index) }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: open ? "chevron.down" : "chevron.right")
                        .font(.caption).foregroundStyle(.secondary).frame(width: 12)
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text(agent["role"].text?.capitalized ?? "Specialist").font(Brand.font(14, .semibold))
                            Text(TeamReview.state(agent)).foregroundStyle(Brand.muted)
                            Spacer()
                            if let id = agent["id"].text { Text(id).font(.caption.monospaced()) }
                        }
                        HStack {
                            Text(agent["model"].text ?? "").lineLimit(1)
                            Spacer()
                            metrics(agent)
                        }.foregroundStyle(.secondary)
                        if let task = agent["task"].text { Text(task) }
                    }.padding(.leading, 4)
                }.contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            .accessibilityIdentifier("assignment-\(agent["id"].text ?? String(index))")
            if open { assignmentDetails(agent) }
        }.padding(12).card(14)
    }

    private func assignmentDetails(_ agent: JSON) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            Divider()
            if let reason = agent["reason"].text, !reason.isEmpty { Text(reason).foregroundStyle(.secondary) }
            if let output = agent["output"].text, !output.isEmpty { Text(output).textSelection(.enabled) }
            let evidence = agent["evidence"].items.compactMap(\.text)
            if !evidence.isEmpty {
                Text("Evidence").fontWeight(.semibold)
                Text(evidence.joined(separator: "\n")).textSelection(.enabled)
            }
            let dependencies = agent["dependsOn"].items.compactMap(\.text)
            if !dependencies.isEmpty { LabeledContent("Depends on", value: dependencies.joined(separator: ", ")) }
            if let requested = agent["requestedEffort"].text ?? agent["effort"].text {
                LabeledContent("Requested effort", value: requested)
            }
            if let effort = agent["effectiveEffort"].text { LabeledContent("Confirmed effort", value: effort) }
            if case .bool(let used) = agent["used"] {
                Label(
                    used ? "Used by the lead" : "Left out by the lead",
                    systemImage: used ? "checkmark.circle" : "minus.circle")
            }
            if review.canRate(agent), store.can("chat"), store.can("session_mode") {
                Divider()
                HStack {
                    Text("Rate for future assignments").foregroundStyle(Brand.muted)
                    Spacer()
                    feedback(true, agent: agent)
                    feedback(false, agent: agent)
                }
            }
        }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 6)
    }

    private func feedback(_ value: Bool, agent: JSON) -> some View {
        let selected = agent["helpful"] == .bool(value)
        return Button {
            issue = nil
            saving = true
            Task {
                defer { saving = false }
                do {
                    try await store.rate(sessionID, report: review, agent: agent, helpful: selected ? nil : value)
                } catch { issue = error.localizedDescription }
            }
        } label: {
            Label(
                value ? "Helpful" : "Missed the mark",
                systemImage: value ? "hand.thumbsup" : "hand.thumbsdown"
            )
            .padding(.horizontal, 8).padding(.vertical, 6)
        }
        .buttonStyle(ActionStyle(selected: selected)).disabled(store.acting || saving || !store.online)
        .accessibilityIdentifier("feedback-\(agent["id"].text ?? "model")-\(value)")
        .accessibilityLabel(value ? "Helpful" : "Missed the mark")
        .accessibilityValue(selected ? "Selected" : "Unselected")
        .accessibilityAddTraits(selected ? [.isSelected] : [])
        .help(selected ? "Remove feedback" : "Rate this specialist")
    }

    @ViewBuilder private func metrics(_ item: JSON) -> some View {
        if let tokens = item["tokens"].int { Text("\(tokens.formatted()) tokens") }
        if let ms = item["elapsedMs"].int, ms > 0 {
            Text(
                ms < 100
                    ? "<0.1s"
                    : Duration.milliseconds(ms).formatted(
                        .units(allowed: [.minutes, .seconds], fractionalPart: .show(length: 1))))
        }
    }

    @ViewBuilder private var timeline: some View {
        let receipts = review.run["receipts"].items
        if !receipts.isEmpty {
            DisclosureGroup("Call timeline (\(receipts.count))") {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(receipts.indices, id: \.self) { i in
                        let item = receipts[i]
                        Divider()
                        HStack {
                            Text(item["taskId"].text ?? "Call \(i + 1)").fontWeight(.medium)
                            Text(item["state"].text?.capitalized ?? "")
                            Spacer()
                            metrics(item)
                        }
                        Text([item["model"], item["effectiveEffort"]].compactMap(\.text).joined(separator: " · "))
                            .foregroundStyle(.secondary)
                        if let problem = item["error"].text, !problem.isEmpty {
                            Text(problem).foregroundStyle(warningColor).textSelection(.enabled)
                        }
                    }
                }.padding(.top, 8)
            }.padding(12).card(14)
        }
    }
}
