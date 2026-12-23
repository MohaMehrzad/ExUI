//! Role IDs are stable across the directory, planner and historical reports.
const DEPARTMENTS: [&str; 10] = [
    "Architecture",
    "Engineering",
    "Product design",
    "Quality",
    "Research",
    "Operations",
    "Documentation",
    "Data",
    "Privacy",
    "Reliability",
];
const SKILLS: [&str; 10] = [
    "Analyst",
    "Planner",
    "Designer",
    "Implementer",
    "Reviewer",
    "Tester",
    "Editor",
    "Investigator",
    "Coordinator",
    "Verifier",
];
const SUBJECTS: [&str; 10] = [
    "Requirements",
    "Project context",
    "Dependencies",
    "Approvals",
    "Reporting",
    "User experience",
    "Evidence quality",
    "Integration",
    "Failure recovery",
    "Cost controls",
];

pub(super) fn template(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let digits = id.strip_prefix('R')?;
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let index = digits.parse::<usize>().ok()?.checked_sub(1)?;
    if index >= 1000 {
        return None;
    }
    let skill = (index / 10) % 10;
    Some((
        DEPARTMENTS[index % 10],
        SKILLS[skill],
        SUBJECTS[(skill + index / 100) % 10],
    ))
}

pub(super) fn assignment(role: &str, nominated: Option<&String>) -> (String, String) {
    if let Some(id) = nominated
        && let Some((department, _, _)) = template(id)
    {
        return (id.clone(), department.into());
    }
    let (department, skill) = match role {
        "architecture" => (0, 1),
        "coding" => (1, 3),
        "design" => (2, 2),
        "review" => (3, 4),
        "verification" => (3, 9),
        "research" => (4, 7),
        "writing" => (6, 6),
        "debugging" => (9, 7),
        "privacy" => (8, 4),
        "operations" => (5, 8),
        _ => (7, 0),
    };
    (
        format!("R{:04}", skill * 10 + department + 1),
        DEPARTMENTS[department].into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinct_roster() {
        let roles = (1..=1000)
            .map(|i| template(&format!("R{i:04}")).unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(roles.len(), 1000);
        for id in ["R0000", "R1001", "R100", "R+001", "r0001", ""] {
            assert!(template(id).is_none())
        }
    }
}
