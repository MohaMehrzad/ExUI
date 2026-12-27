import { describe, expect, it } from "vitest";
import { getList, getString, parseMarkdown, serializeMarkdown, setBody, setFields, slugify } from "@/lib/frontmatter";
import { describeRule, formatRule, parseRule, ruleError } from "@/lib/control/rules";

// Shaped like real agent files: block scalar, comments, nested hooks, unknown keys.
const AGENT = `---
name: code-reviewer
# who uses this: the review workflow
description: >
  Reviews code carefully.
  Use after every change.
tools: Read, Grep, Glob
model: initial
hooks:
  PreToolUse:
    - matcher: Bash
      hooks:
        - type: command
          command: ./check.sh
x-team-owner: platform
---
You are a careful reviewer.

- Be specific.
`;

describe("frontmatter", () => {
  it.each(["\n", "\r\n"])("edits a name without touching dashes or line breaks (%j)", (eol) => {
    const noNewline = ["---", "name: old", "---"].join(eol);
    expect(serializeMarkdown(setBody(parseMarkdown(noNewline), "First line"))).toBe(noNewline + eol + "First line");
    const original = ["---  ", "name: old  # keep", "description: Example---", "extra: |-", "  ---", "  next", "---", "", "Body", "---", ""].join(eol);
    const md = parseMarkdown(original);
    expect(getString(md, "description")).toBe("Example---");
    const edited = serializeMarkdown(setFields(md, { name: "new" }));
    expect(edited).toBe(original.replace("name: old", "name: new"));
    const added = serializeMarkdown(setFields(md, { enabled: true }));
    expect(getString(parseMarkdown(added), "description")).toBe("Example---");
    expect(added.endsWith(["---", "", "Body", "---", ""].join(eol))).toBe(true);
    if (eol === "\r\n") expect(added).not.toMatch(/(?<!\r)\n/);
  });

  it("requires a complete closing line and accepts empty fenced maps", () => {
    expect(parseMarkdown("---\ndescription: incomplete---\n").head).toBeNull();
    expect(parseMarkdown("---\n---\nBody").body).toBe("Body");
    expect(serializeMarkdown(setFields(parseMarkdown("---\nname: a\n---"), {name: "b"}))).toBe("---\nname: b\n---");
  });

  it("returns untouched files byte for byte", () => {
    expect(serializeMarkdown(parseMarkdown(AGENT))).toBe(AGENT);
    const crlf = AGENT.replace(/\n/g, "\r\n");
    expect(serializeMarkdown(parseMarkdown(crlf))).toBe(crlf);
  });

  it("reads fields, folded scalars and comma lists", () => {
    const md = parseMarkdown(AGENT);
    expect(getString(md, "name")).toBe("code-reviewer");
    expect(getString(md, "description")).toBe("Reviews code carefully. Use after every change.\n");
    expect(getList(md, "tools")).toEqual(["Read", "Grep", "Glob"]);
  });

  it("edits one field and keeps comments, block styles, nested maps and unknown keys", () => {
    const md = setFields(parseMarkdown(AGENT), { model: "alternate", tools: ["Read", "Grep"] });
    const out = serializeMarkdown(md);
    expect(out).toContain("model: alternate");
    expect(out).toContain("tools: Read, Grep");
    expect(out).toContain("# who uses this: the review workflow");
    expect(out).toContain("description: >");
    expect(out).toContain("command: ./check.sh");
    expect(out).toContain("x-team-owner: platform");
    expect(out.endsWith("You are a careful reviewer.\n\n- Be specific.\n")).toBe(true);
    // Key order is preserved.
    expect(out.indexOf("name:")).toBeLessThan(out.indexOf("model:"));
    expect(out.indexOf("model:")).toBeLessThan(out.indexOf("hooks:"));
  });

  it("keeps YAML lists as lists and removes emptied keys", () => {
    const skill = "---\nname: deploy\nallowed-tools:\n  - Bash\n  - Read\nargument-hint: '[env]'\n---\nBody";
    const out = serializeMarkdown(setFields(parseMarkdown(skill), { "allowed-tools": ["Bash"], "argument-hint": "" }));
    expect(out).toBe("---\nname: deploy\nallowed-tools:\n  - Bash\n---\nBody");
  });

  it("adds frontmatter to a plain file and edits the body", () => {
    const md = setBody(setFields(parseMarkdown("Just text"), { description: "A rule" }), "New text\n");
    expect(serializeMarkdown(md)).toBe("---\ndescription: A rule\n---\nNew text\n");
  });

  it("reports broken YAML instead of rewriting it", () => {
    const broken = "---\nname: [unclosed\n---\nbody";
    const md = parseMarkdown(broken);
    expect(md.error).toBeTruthy();
    expect(serializeMarkdown(md)).toBe(broken);
    expect(() => setFields(md, { name: "x" })).toThrow();
  });

  it("slugifies names", () => {
    expect(slugify("  Code Reviewer!! ")).toBe("code-reviewer");
  });
});

describe("permission rules", () => {
  it("parses and formats", () => {
    expect(parseRule("Bash(npm test:*)")).toEqual({ tool: "Bash", pattern: "npm test:*" });
    expect(parseRule("WebSearch")).toEqual({ tool: "WebSearch", pattern: null });
    expect(parseRule("Bash(oops")).toBeNull();
    expect(parseRule("(x)")).toBeNull();
    expect(formatRule("Edit", " src/** ")).toBe("Edit(src/**)");
    expect(formatRule("WebSearch", "")).toBe("WebSearch");
  });

  it("describes rules in plain language", () => {
    expect(describeRule("Bash(npm test:*)")).toEqual({ prefix: "Commands starting with ", emphasis: "npm test" });
    expect(describeRule("Bash(git status)")).toEqual({ prefix: "The command ", emphasis: "git status" });
    expect(describeRule("Edit(src/**)")).toEqual({ prefix: "Editing ", emphasis: "src/**" });
    expect(describeRule("WebFetch(domain:docs.rs)")).toEqual({ prefix: "Fetching from ", emphasis: "docs.rs" });
    expect(describeRule("mcp__github")).toEqual({ prefix: "Any tool from MCP server ", emphasis: "github" });
    expect(describeRule("mcp__github__create_issue")).toEqual({ prefix: "Use create_issue from ", emphasis: "github" });
    expect(describeRule("Bash")).toEqual({ prefix: "Any command", emphasis: "" });
  });

  it("validates", () => {
    expect(ruleError("")).toBeTruthy();
    expect(ruleError("Bash(git:* push)")).toBeTruthy();
    expect(ruleError("Bash(git push:*)")).toBeNull();
  });
});
