import SwiftUI

struct ApprovalView: View {
    let input: Pending
    private let questions: [Question]?
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var answers = [String: Question.Answer]()
    @State private var confirmPlan = false

    init(input: Pending) {
        self.input = input
        questions = input.questions
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text(questions?.count ?? 0 > 1 ? "Answer questions" : input.title).brandHeading(22)
                Spacer()
                IconButton(label: "Close request", icon: "xmark") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            if let folder = store.folder { Text(folder).foregroundStyle(Brand.muted).textSelection(.enabled) }
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let detail = input.description, detail != input.toolName && detail != input.title {
                        Text(detail).textSelection(.enabled)
                    }
                    if let reason = input.decisionReason { Text(reason).textSelection(.enabled) }
                    if let path = input.blockedPath { Text(path).textSelection(.enabled) }
                    if let questions {
                        ForEach(questions, id: \.key) { field in
                            QuestionField(
                                field: field,
                                answer: Binding(
                                    get: { answers[field.key] ?? Question.Answer() },
                                    set: { answers[field.key] = $0 }))
                        }
                    } else if input.kind == "question" {
                        Text("This request uses an unsupported form. Open ExUI in your browser to review it.")
                    } else {
                        Text(input.input.formatted).font(.custom("GeistMono-Regular", size: 13))
                            .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).padding()
            }.card()
            if let error = store.error { Text(error).font(Brand.font(13)).foregroundStyle(.red).lineLimit(3) }
            HStack {
                if store.can("stop") {
                    Button(input.kind == "question" ? "Skip" : "Deny", role: .destructive) { respond(false) }
                }
                Spacer()
                if !store.can("approve") || input.allowOnce == false
                    || (input.kind == "question" && questions == nil)
                {
                    Button("Open ExUI in browser") { store.perform { try await $0.openWeb() } }
                } else if let questions {
                    Button("Submit answers") { respond(true) }.buttonStyle(.borderedProminent)
                        .disabled(questions.contains { $0.issue(answers[$0.key] ?? .init()) != nil })
                } else if input.kind == "plan" {
                    Button("Approve and implement…") { confirmPlan = true }
                        .disabled(!store.can("chat") || !store.can("session_mode"))
                } else if input.kind == "permission" {
                    Button("Allow once") { respond(true) }.buttonStyle(.borderedProminent)
                }
            }.disabled(!store.online || store.acting)
        }.padding(24).frame(width: 580, height: 500)
            .confirmationDialog(
                "Implement this plan with workspace access?", isPresented: $confirmPlan, titleVisibility: .visible
            ) {
                Button("Implement in workspace") { respond(true) }
            }
    }

    private func respond(_ allow: Bool) {
        var values: [String: JSON] = [:]
        if allow, let questions {
            for field in questions {
                let answer = answers[field.key] ?? .init()
                guard field.issue(answer) == nil else { return }
                values[field.key] = field.value(answer)
            }
        }
        store.respond(to: input, allow: allow, answers: input.kind == "question" ? values : nil)
    }
}

private struct QuestionField: View {
    let field: Question
    @Binding var answer: Question.Answer

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            Text(field.question).font(Brand.font(16, .semibold)).fixedSize(horizontal: false, vertical: true)
            if let type = field.fieldType {
                Text(
                    [
                        field.required == false ? "Optional" : "Required", field.format ?? type,
                        field.header == field.question ? nil : field.header,
                    ].compactMap { $0 }.joined(separator: " · ")
                )
                .font(Brand.font(12)).foregroundStyle(Brand.muted)
            }
            if let detail = field.description { Text(detail).foregroundStyle(Brand.muted) }
            ForEach(field.options ?? []) { option in
                let selected = answer.selected.contains(option.id)
                Button {
                    answer.choose(option, for: field)
                } label: {
                    HStack(alignment: .top, spacing: 12) {
                        Image(
                            systemName: field.multiple
                                ? (selected ? "checkmark.square.fill" : "square")
                                : (selected ? "checkmark.circle.fill" : "circle")
                        ).foregroundStyle(selected ? Brand.gauge : Brand.muted)
                        VStack(alignment: .leading, spacing: 5) {
                            Text(option.label).font(Brand.font(14, .medium))
                            if let detail = option.description {
                                Text(detail).font(Brand.font(13)).foregroundStyle(Brand.muted)
                            }
                        }
                        Spacer(minLength: 0)
                    }.padding(12).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(ActionStyle(selected: selected))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12).strokeBorder(
                            selected ? Brand.gauge : .primary.opacity(0.1))
                    )
                    .accessibilityLabel(option.label).accessibilityValue(selected ? "Selected" : "Not selected")
            }
            if field.acceptsText {
                let prompt = field.options?.isEmpty == false ? "Something else…" : "Your answer…"
                let value = Binding(get: { answer.other }, set: { answer.type($0, for: field) })
                if field.isSecret == true {
                    SecureField(prompt, text: value).accessibilityLabel("Private answer for \(field.question)")
                    Text("The answer will go to the requesting provider.").font(Brand.font(12)).foregroundStyle(
                        Brand.muted)
                } else {
                    TextField(prompt, text: value).accessibilityLabel("Answer for \(field.question)")
                }
            }
            if let issue = field.issue(answer), issue != "Required" {
                Text(issue).foregroundStyle(.red).font(Brand.font(12))
            }
        }.controlSize(.large)
    }
}
