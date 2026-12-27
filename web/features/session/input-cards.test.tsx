import React from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { api } from "@/lib/api";
import { InputCards } from "./input-cards";
import type { PendingInput } from "@/lib/types";

function input(id: string, createdAt = 0): PendingInput {
  return {
    id, createdAt, kind: "permission", toolName: "Read", input: { file_path: "demo.txt" },
    toolUseId: null, displayName: null, description: null, suggestions: [], blockedPath: null,
    decisionReason: null, agentId: null,
  };
}

const cards = (pending: PendingInput[]) => <InputCards sessionId="demo" cwd="/demo" pending={pending} />;

beforeEach(() => { Element.prototype.scrollIntoView = vi.fn(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); localStorage.clear(); });

it("requires a fresh Enter press after each approval, even on a newly focused control", async () => {
  const post = vi.spyOn(api, "post").mockResolvedValue(null);
  const items = [input("first"), input("second", 1)];
  const ui = render(cards(items));
  await act(async () => { fireEvent.keyDown(document.body, { key: "Enter" }); });
  ui.rerender(cards(items.slice(1)));
  fireEvent.keyDown(document.body, { key: "Enter", repeat: true });
  fireEvent.keyDown(document.body, { key: "Enter", isComposing: true });
  expect(fireEvent.keyDown(screen.getByRole("button", { name: /^Allow/ }), { key: "Enter", repeat: true })).toBe(false);
  expect(post).toHaveBeenCalledTimes(1);
  fireEvent.keyUp(document.body, { key: "Enter" });
  await act(async () => { fireEvent.keyDown(document.body, { key: "Enter" }); });
  expect(post.mock.calls.map(([, body]) => (body as { inputId: string }).inputId)).toEqual(["first", "second"]);
});

it("resets the scroll position for a new decision and keeps it for the same decision", () => {
  const ui = render(cards([input("first")]));
  const list = () => screen.getByRole("region", { name: "Codex is waiting for you" }).parentElement!;
  list().scrollTop = 120;
  ui.rerender(cards([input("first")]));
  expect(list().scrollTop).toBe(120);
  ui.rerender(cards([input("second")]));
  expect(list().scrollTop).toBe(0);
});

it("does not allow a turn-wide permission grant by the Enter shortcut", async () => {
  const post = vi.spyOn(api, "post").mockResolvedValue(null);
  render(cards([{ ...input("grant"), toolName: "Permissions" }]));
  fireEvent.keyDown(document.body, { key: "Enter" });
  expect(post).not.toHaveBeenCalled();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Allow for this turn" })); });
  expect(post).toHaveBeenCalledWith("/api/sessions/demo/answer", expect.objectContaining({
    inputId: "grant", response: { behavior: "allow" },
  }));
});

it("does not answer a tool request behind a device approval prompt", async () => {
  const post = vi.spyOn(api, "post").mockResolvedValue(null);
  const ui = render(<>{cards([input("first")])}<div role="alertdialog">A device wants to connect</div></>);
  fireEvent.keyDown(document.body, { key: "Enter" });
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(post).not.toHaveBeenCalled();
  expect(screen.queryByRole("textbox")).toBeNull();
  ui.rerender(cards([input("first")]));
  await act(async () => { fireEvent.keyDown(document.body, { key: "Enter" }); });
  expect(post).toHaveBeenCalledTimes(1);
});

it("offers persistent permission explicitly and disables plain Allow and Enter", async () => {
  const post = vi.spyOn(api, "post").mockResolvedValue(null);
  const suggestions = [{ type: "agyAlways" }];
  render(cards([{ ...input("agy:1"), allowOnce: false, suggestions }]));
  expect(screen.queryByRole("button", { name: /^Allow/ })).toBeNull();
  fireEvent.keyDown(document.body, { key: "Enter" });
  expect(post).not.toHaveBeenCalled();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Always allow with Antigravity" })); });
  expect(post).toHaveBeenCalledWith("/api/sessions/demo/answer", expect.objectContaining({
    response: { behavior: "allow", updatedPermissions: suggestions },
  }));
});

it("keeps failed decisions retryable and labels the queued correction", async () => {
  const post = vi.spyOn(api, "post").mockRejectedValueOnce(new Error("pipe closed")).mockResolvedValue(null);
  render(cards([input("agy:1")]));
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: /^Allow/ })); });
  expect(localStorage.getItem("exui-approvals")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Deny/ }));
  fireEvent.change(screen.getByLabelText(/Queue a correction/), { target: { value: "Use docs" } });
  fireEvent.keyDown(document.body, { key: "Enter" });
  expect(post).toHaveBeenCalledTimes(1);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Deny and queue" })); });
  expect(post).toHaveBeenLastCalledWith("/api/sessions/demo/answer", expect.objectContaining({
    response: { behavior: "deny", message: "Use docs" },
  }));
});

it("allows optional MCP values to be omitted and rejects invalid integers before sending", async () => {
  const post = vi.spyOn(api, "post").mockResolvedValue(null);
  const questions = [
    { id: "name", question: "Name", fieldType: "string", required: true },
    { id: "amount", question: "Amount", fieldType: "integer", required: false, maximum: 20 },
    { id: "tags", question: "Tags", fieldType: "array", required: false, multiSelect: true,
      isOther: false, options: [{ label: "Shipping", value: "a,b" }] },
  ];
  render(cards([{ ...input("rpc:1"), kind: "question", input: { questions } }]));
  const submit = screen.getByRole("button", { name: "Answer" }) as HTMLButtonElement;
  expect(submit.disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("Answer for: Name"), { target: { value: "Alex" } });
  expect(submit.disabled).toBe(false);
  const optional = screen.getByLabelText("Answer for: Amount");
  for (const value of ["abc", "2.5", "21"]) {
    fireEvent.change(optional, { target: { value } });
    expect(submit.disabled).toBe(true);
    expect(screen.getByRole("alert").textContent).toContain("Enter");
    fireEvent.click(submit);
  }
  expect(post).not.toHaveBeenCalled();
  fireEvent.change(optional, { target: { value: "" } });
  fireEvent.click(screen.getByRole("checkbox", { name: "Shipping" }));
  await act(async () => { fireEvent.click(submit); });
  expect(post).toHaveBeenCalledWith("/api/sessions/demo/answer", expect.objectContaining({
    response: { behavior: "allow", updatedInput: { questions, answers: { name: "Alex", tags: ["a,b"] } } },
  }));
});

it("requires an explicit click for dangerous commands and incomplete ACP previews", () => {
  const post = vi.spyOn(api, "post").mockResolvedValue(null);
  const ui = render(cards([{ ...input("agy:1"), toolName: "Bash", input: { command: "git reset --hard" } }]));
  fireEvent.keyDown(document.body, { key: "Enter" });
  ui.rerender(cards([{ ...input("agy:2"), toolName: "Tool" }]));
  fireEvent.keyDown(document.body, { key: "Enter" });
  expect(post).not.toHaveBeenCalled();
});
it("allows an empty selection when the schema requires a list with zero entries", async () => {
  const post = vi.spyOn(api, "post").mockResolvedValue(null);
  const questions = [{ id: "tags", fieldType: "array", multiSelect: true, required: true, minItems: 0, maxItems: 0, question: "Tags", options: [{ label: "A" }] }];
  render(cards([{ ...input("rpc:1"), kind: "question", input: { questions } }]));
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Answer" })); });
  expect(post).toHaveBeenCalledWith("/api/sessions/demo/answer", expect.objectContaining({
    response: { behavior: "allow", updatedInput: { questions, answers: { tags: [] } } },
  }));
});
