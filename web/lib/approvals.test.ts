import { beforeEach, describe, expect, it } from "vitest";
import { approvalCount, approvalKey, rememberApproval } from "@/lib/approvals";

describe("approvals", () => {
  beforeEach(() => localStorage.clear());

  it("keys a request by the rule Codex suggests, else by tool and command start", () => {
    expect(approvalKey("Bash", { command: "npm test -- --watch" }, { type: "addRules", rules: [{ toolName: "Bash", ruleContent: "npm test:*" }] })).toBe("Bash(npm test:*)");
    expect(approvalKey("Edit", {}, { type: "setMode", mode: "acceptEdits" })).toBe("mode:acceptEdits");
    expect(approvalKey("Bash", { command: `npm  test "a b"` })).toBe("Bash:npm test");
    expect(approvalKey("WebFetch", { url: "x" })).toBe("WebFetch");
  });

  it("counts per folder", () => {
    rememberApproval("/p", "Bash:npm test");
    rememberApproval("/p", "Bash:npm test");
    rememberApproval("/q", "Bash:npm test");
    expect(approvalCount("/p", "Bash:npm test")).toBe(2);
    expect(approvalCount("/q", "Bash:npm test")).toBe(1);
    expect(approvalCount("/p", "Bash:ls")).toBe(0);
  });

  it("forgets the least recently allowed kinds past the limit", () => {
    for (let i = 0; i < 205; i++) rememberApproval("/p", `k${i}`, i);
    expect(approvalCount("/p", "k0")).toBe(0);
    expect(approvalCount("/p", "k204")).toBe(1);
  });
});
