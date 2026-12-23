import { describe, expect, it } from "vitest";
import { AGENT, SKILL } from "@/features/control/kinds";
import { appCommandHref, appCommands } from "@/features/control/app-commands";
import { effortsFor, modelFor, windowLabel } from "@/lib/codex";
import { agentFields, prefixRule, setAgentField } from "@/lib/codex-resources";
import { getString, parseMarkdown } from "@/lib/frontmatter";

describe("Codex resource editing", () => {
  it("round trips a generated agent and keeps comments when changing a field", () => {
    const source = AGENT.template("reviewer", 'Check "edits"\ncarefully').replaceAll("\n", "\r\n") + 'model = "original" # note\r\n# another note\r\n';
    const changed = setAgentField(source, "model", "alternate");
    expect(changed).toBe(source.replace('"original"', '"alternate"'));
    expect(agentFields(changed)).toMatchObject({ model: "alternate", description: 'Check "edits"\ncarefully' });
    expect(agentFields(setAgentField(changed, "model", ""))?.model).toBeUndefined();
  });

  it("rejects ambiguous and multiline TOML for the form, leaving it to the file editor", () => {
    for (const source of ['name = "x"\nname = "y"', '[table]\nmodel = "x"', 'text = """hello\nworld"""', "model = 'v'"]) {
      expect(agentFields(source)).toBeNull();
      expect(() => setAgentField(source, "model", "next")).toThrow();
    }
  });

  it("quotes a skill description even if it includes frontmatter delimiters", () => {
    const description = "Review: one\n---\ntwo";
    expect(getString(parseMarkdown(SKILL.template("review", description)), "description")).toBe(description);
  });

  it("writes an exact Starlark argv prefix, rejecting ambiguous shell text", () => {
    expect(prefixRule("git  status", "prompt")).toBe('prefix_rule(pattern=["git", "status"], decision="prompt")\n');
    for (const cmd of ["", "*", "cat a; echo b", 'sh "a b"', "one\ntwo", "a | b", "$(cat x)"]) expect(prefixRule(cmd, "allow")).toBeNull();
  });
});

describe("Codex session controls", () => {
  it("keeps slash commands available beside equally named skills", () => {
    const skills = [{ skill: true, name: "model" }];
    expect(appCommands(skills).some((c) => c.name === "model")).toBe(true);
    expect(appCommandHref("/model", skills, null)).toBe("/control?section=models");
    expect(appCommandHref("$model", skills, null)).toBeNull();
  });

  it("offers only supported reasoning efforts", () => {
    const model = { value: "local", displayName: "Local" };
    expect(effortsFor({ ...model, supportsEffort: false })).toHaveLength(1);
    expect(effortsFor({ ...model, supportedEffortLevels: ["medium", "high"] }).map((e) => e.value)).toEqual(["", "medium", "high"]);
  });

  it("uses the default model, preserves order and accepts new supported levels", () => {
    const astra = { value: "astra", displayName: "Astra", isDefault: true, supportedEffortLevels: ["xhigh", "max", "ultra", "persistent", "future_level", "ultra", "--bad", ""] };
    const luna = { value: "luna", displayName: "Luna", supportedEffortLevels: ["low", "max"] };
    const catalog = [luna, astra];
    expect(effortsFor(modelFor(catalog)).map((e) => e.label)).toEqual(["Default", "Extra high", "Max", "Ultra", "Persistent", "Future level"]);
    expect(effortsFor(modelFor(catalog, "luna")).map((e) => e.value)).toEqual(["", "low", "max"]);
    expect(effortsFor(modelFor(catalog, "custom"))).toHaveLength(1);
    expect(effortsFor({ ...astra, supportedEffortLevels: [] })).toHaveLength(1);
    expect(effortsFor({ ...astra, supportsEffort: false })).toHaveLength(1);
  });

  it("labels the actual usage windows supplied by the account", () => {
    expect(windowLabel("primary", 300)).toBe("5-hour limit");
    expect(windowLabel("secondary", 10080)).toBe("7-day limit");
    expect(windowLabel("secondary", null)).toBe("Secondary limit");
  });
});
