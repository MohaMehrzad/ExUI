// Codex resource templates. Agent TOML and rule Starlark are edited as raw files,
// keeping comments, quoting and extra settings exactly as authored.
import type { KindConfig } from "@/features/control/files";

export const AGENT: KindConfig = {
  kind: "agent", noun: "agent", creatable: true, fields: [], bodyLabel: "Agent configuration",
  template: (name, description) => [
    `name = ${JSON.stringify(name)}`,
    `description = ${JSON.stringify(description || `Use for ${name.replaceAll("-", " ")} tasks.`)}`,
    `developer_instructions = ${JSON.stringify(`You are a ${name.replaceAll("-", " ")} specialist. Complete the assigned task, check your work and report the result.`)}`,
    "",
  ].join("\n"),
};

export const SKILL: KindConfig = {
  kind: "skill", noun: "skill", creatable: true,
  fields: [
    { key: "name", label: "Name", type: "text", mono: true, help: "Invoke the skill by typing $name in a message." },
    { key: "description", label: "What it does and when to use it", type: "textarea", help: "Keep this concise and explain when to choose the skill." },
  ],
  bodyLabel: "Instructions",
  bodyHelp: "Steps Codex follows when you use the skill. Reference supporting files in the skill folder.",
  template: (name, description) =>
    `---\nname: ${name}\ndescription: ${JSON.stringify(description || `Use for ${name.replaceAll("-", " ")} tasks.`)}\n---\n# ${name}\n\n${description || "Follow the project guidance, complete the task and verify the result."}\n`,
};

export const RULE: KindConfig = {
  kind: "rule", noun: "rule", creatable: true, fields: [], bodyLabel: "Command rules",
  template: (name, description) => `# ${(description || name).replace(/[\r\n]+/g," ")}\n`,
};

export const MEMORY: KindConfig = {
  kind: "memory", noun: "instructions", creatable: false, fields: [], bodyLabel: "Instructions", template: () => "",
};

export const AUTO_MEMORY: KindConfig = { ...MEMORY, kind: "auto-memory", noun: "memory" };

export const HOOKS: KindConfig = {
  kind: "hooks", noun: "hooks", creatable: false, fields: [], bodyLabel: "Hooks",
  template: () => '{\n  "hooks": {}\n}\n',
};
