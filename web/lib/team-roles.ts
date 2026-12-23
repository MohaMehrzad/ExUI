// Mirrors the engine's stable role IDs. Titles describe available work, never an active model.
export const departments = [
  "Architecture", "Engineering", "Product design", "Quality", "Research",
  "Operations", "Documentation", "Data", "Privacy", "Reliability",
] as const;
const subjects = [
  "Requirements", "Project context", "Dependencies", "Approvals", "Reporting",
  "User experience", "Evidence quality", "Integration", "Failure recovery", "Cost controls",
] as const;
const roles = [
  ["Analyst", "Trace inputs for"], ["Planner", "Set acceptance criteria for"],
  ["Designer", "Sketch alternatives for"], ["Implementer", "Propose changes to"],
  ["Reviewer", "Challenge assumptions about"], ["Tester", "Reproduce edge cases in"],
  ["Editor", "Explain decisions about"], ["Investigator", "Investigate failures in"],
  ["Coordinator", "Resolve dependencies for"], ["Verifier", "Independently check"],
] as const;

export function roleAt(index: number) {
  const department = departments[index % 10]!;
  const skill = Math.floor(index / 10) % 10;
  const [title, action] = roles[skill]!;
  const subject = subjects[(skill + Math.floor(index / 100)) % 10]!;
  return { id: "R" + String(index + 1).padStart(4, "0"), department, title, subject, duty: action + " " + subject.toLowerCase() };
}

export function teamRole(id?: string) {
  if (!id || !/^R\d{4}$/.test(id)) return;
  const index = Number(id.slice(1)) - 1;
  if (index >= 0 && index < 1000) return roleAt(index);
}
