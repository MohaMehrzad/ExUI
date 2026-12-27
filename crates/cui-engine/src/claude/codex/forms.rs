//! MCP form-mode elicitation. Build controls and validate responses against
//! the same provider schema. Never trust a schema echoed by the browser.
use anyhow::{Context, Result, bail, ensure};
use regex_automata::meta::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

fn constraints(field: &Value, key: &str) -> Result<()> {
    for (lo, hi) in [("minItems", "maxItems"), ("minLength", "maxLength")] {
        let min = field.get(lo).map_or(Some(0), Value::as_u64);
        let max = field.get(hi).map_or(Some(u64::MAX), Value::as_u64);
        ensure!(
            matches!((min,max),(Some(a),Some(b)) if a <= b),
            "Invalid limits for {key}."
        );
    }
    let min = field
        .get("minimum")
        .map_or(Some(f64::NEG_INFINITY), Value::as_f64);
    let max = field
        .get("maximum")
        .map_or(Some(f64::INFINITY), Value::as_f64);
    ensure!(
        matches!((min,max),(Some(a),Some(b)) if a <= b),
        "Invalid numeric limits for {key}."
    );
    ensure!(
        field
            .get("format")
            .is_none_or(|f| matches!(f.as_str(), Some("email" | "uri" | "date" | "date-time"))),
        "Unsupported format for {key}."
    );
    Ok(())
}

fn pattern(spec: &Value) -> Result<Option<Regex>> {
    let Some(value) = spec.get("pattern") else {
        return Ok(None);
    };
    let source = value.as_str().context("Invalid form pattern.")?;
    ensure!(source.len() <= 4096, "Form pattern is too long.");
    Ok(Some(
        Regex::builder()
            .configure(Regex::config().nfa_size_limit(Some(1024 * 1024)))
            .build(source)
            .context("Unsupported form pattern.")?,
    ))
}

fn options(spec: &Value) -> Result<Vec<Value>> {
    if spec["type"] == "boolean" {
        return Ok(vec![json!({"label":"true"}), json!({"label":"false"})]);
    }
    let multi = spec["type"] == "array";
    let items = if multi { &spec["items"] } else { spec };
    let variants = items.get(if multi { "anyOf" } else { "oneOf" });
    let choices = variants.or_else(|| items.get("enum"));
    let Some(choices) = choices else {
        ensure!(!multi, "Only enumerated lists are supported.");
        return Ok(vec![]);
    };
    let choices = choices
        .as_array()
        .filter(|v| !v.is_empty())
        .context("Invalid form choices.")?;
    let mut result = Vec::new();
    let mut values = HashSet::new();
    for (i, choice) in choices.iter().enumerate() {
        let value = if variants.is_some() {
            &choice["const"]
        } else {
            choice
        };
        let value = value.as_str().context("Form choices must be strings.")?;
        ensure!(values.insert(value), "Duplicate form choice.");
        let title = choice
            .get("title")
            .or_else(|| items["enumNames"].get(i))
            .and_then(Value::as_str)
            .unwrap_or(value);
        result.push(json!({"label":title,"value":value}));
    }
    Ok(result)
}

pub(super) fn questions(schema: &Value) -> Result<Vec<Value>> {
    ensure!(schema["type"] == "object", "Expected a form schema.");
    let map = schema["properties"]
        .as_object()
        .context("Missing form fields.")?;
    let required = schema
        .get("required")
        .map_or(Some(&[][..]), |r| r.as_array().map(Vec::as_slice))
        .context("Invalid required fields.")?;
    ensure!(
        required
            .iter()
            .all(|r| r.as_str().is_some_and(|s| map.contains_key(s))),
        "Unknown required field."
    );
    let mut questions = Vec::new();
    for (key, field) in map {
        let kind = field["type"].as_str().unwrap_or_default();
        ensure!(
            matches!(kind, "boolean" | "number" | "integer" | "string" | "array"),
            "Unsupported field type for {key}."
        );
        constraints(field, key)?;
        pattern(field)?;
        let options = options(field)?;
        questions.push(json!({
            "id": key, "question": key, "header":field["title"].as_str().unwrap_or(key),
            "description":field["description"],"options":options,"isOther":false,"multiSelect":kind=="array",
            "required":required.iter().any(|v|v==key), "fieldType":kind,
            "minimum":field["minimum"],"maximum":field["maximum"],
            "minLength":field["minLength"],"maxLength":field["maxLength"],
            "minItems":field["minItems"],"maxItems":field["maxItems"],"format":field["format"]
        }));
    }
    Ok(questions)
}

fn valid_format(format: &Value, s: &str) -> bool {
    match format.as_str() {
        Some("email") => s.split_once('@').is_some_and(|(name, domain)| {
            !name.is_empty()
                && !domain.is_empty()
                && !domain.contains('@')
                && !s.contains(char::is_whitespace)
        }),
        Some("uri") => !s.contains(char::is_whitespace) && url::Url::parse(s).is_ok(),
        Some("date-time") => {
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).is_ok()
        }
        Some("date") => {
            s.len() == 10
                && time::OffsetDateTime::parse(
                    &format!("{s}T00:00:00Z"),
                    &time::format_description::well_known::Rfc3339,
                )
                .is_ok()
        }
        _ => true,
    }
}

fn contains(options: &[Value], value: &Value) -> bool {
    options
        .iter()
        .any(|o| o.get("value").unwrap_or(&o["label"]) == value)
}

fn within(n: usize, lo: &Value, hi: &Value) -> bool {
    (lo.as_u64().unwrap_or(0)..=hi.as_u64().unwrap_or(u64::MAX)).contains(&(n as u64))
}

fn parse_value(key: &str, spec: &Value, raw: &Value) -> Result<Value> {
    let options = options(spec)?;
    if spec["type"] == "array" {
        let items = raw
            .as_array()
            .with_context(|| format!("Select values for {key}."))?;
        ensure!(
            within(items.len(), &spec["minItems"], &spec["maxItems"]),
            "Check the number of selections for {key}."
        );
        let mut distinct = HashSet::new();
        ensure!(
            items
                .iter()
                .all(|item| contains(&options, item) && distinct.insert(item)),
            "Invalid selection for {key}."
        );
        return Ok(raw.clone());
    }
    let s = raw
        .as_str()
        .with_context(|| format!("Provide a value for {key}."))?;
    ensure!(
        options.is_empty() || contains(&options, raw),
        "Select an offered value for {key}."
    );
    match spec["type"].as_str() {
        Some("boolean") => {
            Ok(Value::Bool(s.parse::<bool>().with_context(|| {
                format!("Choose true or false for {key}.")
            })?))
        }
        Some("integer" | "number") => {
            let number = serde_json::from_str::<serde_json::Number>(s.trim())
                .with_context(|| format!("Enter a number for {key}."))?;
            ensure!(
                spec["type"] != "integer" || number.is_i64() || number.is_u64(),
                "Enter a whole number for {key}."
            );
            let compare = |bound: &Value| {
                let bound = bound.as_number()?;
                let whole = |n: &serde_json::Number| {
                    n.as_i64()
                        .map(i128::from)
                        .or_else(|| n.as_u64().map(i128::from))
                };
                if let Some((value, limit)) = whole(&number).zip(whole(bound)) {
                    Some(value.cmp(&limit))
                } else {
                    number.as_f64()?.partial_cmp(&bound.as_f64()?)
                }
            };
            ensure!(
                compare(&spec["minimum"]) != Some(std::cmp::Ordering::Less)
                    && compare(&spec["maximum"]) != Some(std::cmp::Ordering::Greater),
                "Value outside the allowed range for {key}."
            );
            Ok(Value::Number(number))
        }
        Some("string") => {
            ensure!(
                within(s.chars().count(), &spec["minLength"], &spec["maxLength"]),
                "Check the length of {key}."
            );
            ensure!(
                valid_format(&spec["format"], s) && pattern(spec)?.is_none_or(|re| re.is_match(s)),
                "Check the format of {key}."
            );
            Ok(raw.clone())
        }
        _ => bail!("Unsupported field type for {key}."),
    }
}

pub(super) fn content(schema: &Value, answers: &Value) -> Result<Value> {
    let properties = schema["properties"]
        .as_object()
        .context("Missing form fields.")?;
    ensure!(
        properties.is_empty() || answers.is_object(),
        "Expected a form response."
    );
    let mut content = Map::new();
    for (key, spec) in properties {
        let required = schema["required"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == key));
        let raw = &answers[key];
        if raw.is_null()
            || raw.as_str().is_some_and(|s| s.trim().is_empty()) && !contains(&options(spec)?, raw)
            || spec["type"] == "array" && raw.as_array().is_some_and(Vec::is_empty) && !required
        {
            ensure!(!required, "Complete the required field {key}.");
            continue;
        }
        content.insert(key.clone(), parse_value(key, spec, raw)?);
    }
    Ok(Value::Object(content))
}

#[test]
fn validate_optional_shapes_and_large_integers_without_rounding() {
    let schema = json!({"type":"object","properties":{"count":{"type":"integer","maximum":9007199254740992u64}}});
    for bad in [
        json!([]),
        json!({"count":[]}),
        json!({"count":"9007199254740993"}),
    ] {
        assert!(content(&schema, &bad).is_err());
    }
    assert_eq!(
        content(&schema, &json!({"count":"9007199254740992"})).unwrap()["count"],
        9007199254740992u64
    );
    let schema = json!({"type":"object","properties":{"tags":{"type":"array","minItems":0,"maxItems":0,"items":{"type":"string","enum":["a"]}}},"required":["tags"]});
    assert_eq!(
        content(&schema, &json!({"tags":[]})).unwrap(),
        json!({"tags":[]})
    );
}
