import { describe, expect, it } from "vitest";
import { auditDetail, auditLabel } from "@/features/control/audit";

const SID = "41d52c48-b479-4f78-b97a-f12d60f59702";

it("distinguishes ExUI update checks and preferences from a Codex upgrade", () => {
  expect(auditLabel("exui.check")).toBe("Checked for ExUI updates");
  expect(auditLabel("exui.enable")).toBe("Turned on automatic ExUI updates");
  expect(auditLabel("exui.disable")).toBe("Turned off automatic ExUI updates");
  expect(auditLabel("cli.update")).toBe("Updated Codex");
});

describe("auditDetail", () => {
  it("turns an answered request into words and a link, not a raw id", () => {
    expect(auditDetail("permission.answer", `${SID} Edit allow`)).toEqual({ text: "Edit · allowed", sessionId: SID });
    expect(auditDetail("permission.answer", `${SID} Bash deny`)).toEqual({ text: "Bash · denied", sessionId: SID });
  });
  it("names the mode a session switched to", () => {
    expect(auditDetail("session.mode", `${SID} acceptEdits`)).toEqual({ text: "No prompts", sessionId: SID });
  });
  it("links session actions that carry nothing else", () => {
    expect(auditDetail("session.delete", SID)).toEqual({ text: null, sessionId: SID });
    expect(auditDetail("session.rewind", `${SID} 9f0c`)).toEqual({ text: null, sessionId: SID });
  });
  it("hides a removed device's id but keeps a name", () => {
    expect(auditDetail("device.revoke", SID)).toEqual({ text: null });
    expect(auditDetail("device.revoke", "iPhone · app")).toEqual({ text: "iPhone · app" });
  });
  it("shortens home paths in other details", () => {
    expect(auditDetail("workspace.trust", "/Users/someone/Projects/x")).toEqual({ text: "~/Projects/x" });
    expect(auditDetail("settings.write", null)).toEqual({ text: null });
  });
});
