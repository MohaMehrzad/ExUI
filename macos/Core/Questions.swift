import Foundation

/// The provider expects the choice value, which can differ from its visible label.
/// Numbers travel as strings so a large integer cannot be rounded on the way to Rust.
struct Question: Decodable, Sendable {
    struct Option: Decodable, Identifiable, Sendable {
        let label: String
        let description, value: String?
        var id: String { value ?? label }
    }

    let id: String?
    let question: String
    let header, description, fieldType, format: String?
    let options: [Option]?
    let multiSelect, isOther, required, isSecret: Bool?
    let minItems, maxItems, minLength, maxLength: Int?
    let minimum, maximum: Decimal?

    var key: String { id ?? question }
    var multiple: Bool { multiSelect == true || fieldType == "array" }
    var acceptsText: Bool { options?.isEmpty != false || isOther != false }
    var supported: Bool {
        let values = (options ?? []).map(\.id)
        return !key.isEmpty && !question.isEmpty && Set(values).count == values.count
            && ["string", "number", "integer", "boolean", "array"].contains(fieldType ?? "string")
            && (fieldType != "array" || !values.isEmpty)
    }

    struct Answer: Sendable {
        var selected = [String]()
        var other = ""

        mutating func choose(_ option: Option, for question: Question) {
            if !question.multiple { other = "" }
            if selected.contains(option.id), question.multiple || question.required == false {
                selected.removeAll { $0 == option.id }
            } else if question.multiple {
                selected.append(option.id)
            } else {
                selected = [option.id]
            }
        }

        mutating func type(_ text: String, for question: Question) {
            other = text
            if !text.isEmpty && !question.multiple { selected = [] }
        }
    }

    func value(_ answer: Answer) -> JSON? {
        var items = answer.selected
        let plain = answer.other.trimmingCharacters(in: .whitespacesAndNewlines)
        if acceptsText && (!plain.isEmpty || (isSecret == true && !answer.other.isEmpty)) {
            items.append(fieldType == "string" || isSecret == true ? answer.other : plain)
        }
        if required == false && items.isEmpty { return nil }
        if fieldType == "array" { return .array(items.map(JSON.string)) }
        return .string(items.joined(separator: ", "))
    }

    func issue(_ answer: Answer) -> String? {
        guard let value = value(answer) else { return nil }
        let text = value.text ?? ""
        if multiple {
            let count = fieldType == "array" ? value.items.count : answer.selected.count
            if let minItems, count < minItems { return "Select at least \(minItems)." }
            if let maxItems, count > maxItems { return "Select at most \(maxItems)." }
            if fieldType == "array" { return nil }
        }
        guard !text.isEmpty || !answer.selected.isEmpty else { return "Required" }
        if fieldType == "integer" || fieldType == "number" {
            guard text.wholeMatch(of: /-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/) != nil,
                let n = Decimal(string: text, locale: Locale(identifier: "en_US_POSIX")), !n.isNaN
            else {
                return "Enter a valid number."
            }
            if fieldType == "integer" && Int64(text) == nil && UInt64(text) == nil {
                return "Enter a whole number."
            }
            if let minimum, n < minimum { return "Enter at least \(minimum)." }
            if let maximum, n > maximum { return "Enter at most \(maximum)." }
        }
        if fieldType == "string" {
            let count = text.unicodeScalars.count
            if let minLength, count < minLength { return "Enter at least \(minLength) characters." }
            if let maxLength, count > maxLength { return "Enter at most \(maxLength) characters." }
            switch format {
            case "email":
                if text.wholeMatch(of: /[^\s@]+@[^\s@]+/) == nil { return "Enter an email address." }
            case "uri":
                if text.contains(where: \.isWhitespace) || URL(string: text)?.scheme == nil {
                    return "Enter an absolute URI."
                }
            case "date":
                let style = Date.ISO8601FormatStyle().year().month().day()
                if let date = try? style.parse(text), date.formatted(style) == text { return nil }
                return "Enter a date as YYYY-MM-DD."
            case "date-time":
                if (try? Date(text, strategy: .iso8601)) == nil
                    && (try? Date(text, strategy: .iso8601.time(includingFractionalSeconds: true))) == nil
                {
                    return "Enter a date and time with a time zone."
                }
            default: break
            }
        }
        return nil
    }
}

extension Pending {
    var questions: [Question]? {
        guard kind == "question", let bytes = try? JSONEncoder().encode(input["questions"]),
            let fields = try? JSONDecoder().decode([Question].self, from: bytes),
            !fields.isEmpty, fields.allSatisfy(\.supported), Set(fields.map(\.key)).count == fields.count
        else { return nil }
        return fields
    }

    var title: String {
        if kind == "question" { return "Answer a question" }
        if kind == "plan" { return "Review the plan" }
        return displayName ?? toolName
    }
}
