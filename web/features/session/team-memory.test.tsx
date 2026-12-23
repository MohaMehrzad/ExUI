import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TeamMemory } from "@/features/session/team-memory";
import { api, ApiError } from "@/lib/api";
import type { ProjectMemory } from "@/lib/types/generated/ProjectMemory";

const path = "/trusted/example";
const getPath = "/api/control/team-memory?project=%2Ftrusted%2Fexample";
const postPath = getPath + "&scope=branch-1";
const empty: ProjectMemory = { scope: "branch-1", revision: 7, chatgpt: false, antigravity: false, entries: [] };
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const fill = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const mount = (project: string | null) => render(
  <QueryClientProvider client={new QueryClient()}>
    <TeamMemory project={project} />
  </QueryClientProvider>,
);
async function open(initial = empty) {
  vi.spyOn(api, "get").mockResolvedValue(initial);
  mount(path);
  fireEvent.click(button("Manage memory"));
  await screen.findByRole("button", { name: "Add note" });
  expect(api.get).toHaveBeenCalledWith(getPath);
}

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe("project memory", () => {
  it("never requests notes without a trusted project", () => {
    const get = vi.spyOn(api, "get");
    mount(null);
    expect(screen.queryByRole("button", { name: "Manage memory" })).toBeNull();
    expect(get).not.toHaveBeenCalled();
  });

  it("binds preview, approval and save to one reviewed source, scope and revision", async () => {
    const post = vi.spyOn(api, "post").mockResolvedValueOnce({ text: "first", digest: "one" })
      .mockResolvedValueOnce({ text: "second", digest: "two" }).mockResolvedValueOnce({ ...empty, revision: 8 });
    await open();
    fireEvent.click(button("Add note"));
    fill("Project fact or decision", "界".repeat(667));
    expect(button("Approve note").disabled).toBe(true);
    fill("Project fact or decision", "  Use cedar.  ");
    fill("Source file", "a.md");
    fireEvent.click(screen.getByRole("checkbox", { name: /Include the source/ }));
    expect(button("Approve note").disabled).toBe(true);
    fireEvent.click(button("Preview source"));
    await screen.findByText("first");
    expect(post).toHaveBeenCalledWith(postPath, { action: "preview", expectedRevision: 7, anchor: "a.md" });
    fireEvent.click(screen.getByRole("checkbox", { name: /I approve/ }));
    expect(button("Approve note").disabled).toBe(false);
    fill("Source file", "b.md");
    expect(screen.queryByText("first")).toBeNull();
    expect(button("Approve note").disabled).toBe(true);
    fireEvent.click(button("Preview source"));
    await screen.findByText("second");
    fireEvent.click(screen.getByRole("checkbox", { name: /I approve/ }));
    fill("Related files", "b.md");
    expect(button("Approve note").disabled).toBe(true);
    fill("Related files", "a.md");
    fireEvent.click(button("Approve note"));
    await screen.findByText("Approved note saved.");
    expect(post).toHaveBeenLastCalledWith(postPath, {
      action: "save", expectedRevision: 7, anchor: "b.md", dependencies: ["a.md"], includeSource: true,
      sourceDigest: "two", text: "Use cedar.",
    });
    expect(screen.getByText("Local notes only")).toBeTruthy();
  });

  it("keeps a failed edit for review and requires manual reload after a scope or revision conflict", async () => {
    const post = vi.spyOn(api, "post").mockRejectedValue(new ApiError(409, "conflict", "Revision changed."));
    await open();
    fireEvent.click(button("Add note"));
    fill("Project fact or decision", "Keep this draft.");
    fireEvent.click(button("Approve note"));
    await screen.findByRole("alert");
    expect(screen.getByDisplayValue("Keep this draft.")).toBeTruthy();
    expect(button("Approve note").disabled).toBe(true);
    expect(post).toHaveBeenCalledTimes(1);
    fireEvent.click(button("Discard draft and reload"));
    await screen.findByText("Local notes only");
    expect(api.get).toHaveBeenCalledTimes(2);
  });

  it("shows withheld notes and requires confirmation before removal at the latest policy revision", async () => {
    const stale: ProjectMemory = { ...empty, entries: [{
      id: "n", revision: 6, text: "Fact", status: "stale", updatedAt: 123, expiresAt: 456, anchor: "README.md",
      dependencies: [], includeSource: false, sourceDigest: null,
    }] };
    const post = vi.spyOn(api, "post")
      .mockResolvedValueOnce({ ...stale, chatgpt: true, antigravity: true, revision: 8 })
      .mockResolvedValueOnce({ ...empty, revision: 9 });
    await open(stale);
    expect(screen.getByText("Source changed · Withheld")).toBeTruthy();
    fireEvent.click(button("Allow both accounts"));
    await screen.findByText("Sharing with both accounts");
    expect(post).toHaveBeenCalledWith(postPath, { action: "policy", expectedRevision: 7, chatgpt: true, antigravity: true });
    fireEvent.click(button("Remove"));
    expect(post).toHaveBeenCalledTimes(1);
    fireEvent.click(button("Confirm removal"));
    await screen.findByText("Note removed.");
    expect(post).toHaveBeenLastCalledWith(postPath, { action: "delete", expectedRevision: 8, id: "n" });
  });
});
