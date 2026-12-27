import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TeamPicker } from "@/features/session/agent-team";
import { ASTRA, NEON, teamDefaults } from "@/lib/agent-team";
import { api } from "@/lib/api";
import type { TeamCatalog, TeamOptions } from "@/lib/types";

const opus = "claude-opus-5-5-high";
const sonnet = "claude-sonnet-5-5-medium";
const google: TeamCatalog["google"] = {
  installed: true,
  models: [
    { value: NEON, displayName: "Gemini Neon (XHigh)" },
    { value: opus, displayName: "Claude Opus 5.5 (High)" },
    { value: sonnet, displayName: "Claude Sonnet 5.5 (Medium)" },
  ],
  limits: [{ name: "Weekly", remaining: 91, reset: null }],
  claudeLimits: [{ name: "Five Hour", remaining: 12, reset: null }],
  error: null,
};

const button = (name: string | RegExp) => screen.getByRole("button", { name });
const checkbox = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name });

const astra = { value: ASTRA, displayName: "Astra", supportedEffortLevels: ["medium", "xhigh"] };
const sol = { value: "gpt-6.2-sol", displayName: "Sol", supportedEffortLevels: ["high"] };
const down = { ...google, models: [], error: "Antigravity discovery failed." };

async function open(team: TeamOptions | null = null, catalog = google, models = [astra]) {
  const select = vi.fn();
  const client = new QueryClient();
  const teamData: TeamCatalog = { google: catalog, astra: ASTRA, neon: NEON, maxWorkers: 6, performance: [] };
  vi.spyOn(api, "get").mockImplementation(async (path) => {
    if (path === "/api/control/agent-team") return teamData;
    if (path === "/api/control/models") return { models };
    throw new Error("Unexpected model request");
  });
  const picker = (current: TeamOptions | null) => <QueryClientProvider client={client}>
    <TeamPicker scope="session" project={null} team={current} selectTeam={select} />
  </QueryClientProvider>;
  const { rerender } = render(picker(team));
  fireEvent.click(button(/^Agent team/));
  await screen.findByText(/GPT · \d+ Gemini · \d+ Claude/);
  return Object.assign(select, { updateTeam: (current: TeamOptions) => rerender(picker(current)) });
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Antigravity specialists", () => {
  it("discloses executor context and image requirements in the composer bar", () => {
    const { rerender } = render(<TeamPicker scope="session" project={null} team={teamDefaults} selectTeam={vi.fn()}
      executor={NEON} executorUsesAntigravity executorStatus="Neon XHigh is unavailable." />);
    const disclosure = "Antigravity receives workspace context and any images you attach.";
    expect(screen.getByText(disclosure)).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain("Neon XHigh is unavailable.");
    rerender(<TeamPicker scope="session" project={null} team={teamDefaults} selectTeam={vi.fn()} executor={ASTRA} />);
    expect(screen.queryByText(disclosure)).toBeNull();
    expect(screen.queryByText("Neon XHigh is unavailable.")).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("stays selected until you change the executor");
  });

  it("does not overwrite a new executor when saving an open team editor", async () => {
    const select = await open(teamDefaults);
    fireEvent.click(button(/^Astra 6.3/));
    const workspace = { model: ASTRA, effort: "xhigh" };
    select.updateTeam({ ...teamDefaults, workspace });
    fireEvent.click(button("Save team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, lead: "astra", workspace });
  });

  it("shows independent quotas and keeps the chosen Claude models while filtering or switching leads", async () => {
    const select = await open();
    expect(screen.getByText("1 GPT · 1 Gemini · 2 Claude")).toBeTruthy();
    expect(screen.getByText(/Gemini remaining/).textContent).toBe("Gemini remaining · weekly 91%");
    expect(screen.getByText(/Claude remaining/).textContent).toContain("5-hour 12%");
    fireEvent.click(button("Choose models"));
    fireEvent.click(button("Claude"));
    expect(screen.queryByRole("checkbox", { name: NEON })).toBeNull();
    fireEvent.click(checkbox(opus));
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "sonnet" } });
    expect(screen.queryByRole("checkbox", { name: opus })).toBeNull();
    fireEvent.click(checkbox(sonnet));
    fireEvent.click(button(/^Neon XHigh/));
    fireEvent.click(button("GPT"));
    fireEvent.click(checkbox(ASTRA));
    fireEvent.click(button("Selected"));
    expect([ASTRA, opus, sonnet].map((id) => checkbox(id).checked)).toEqual([true, true, true]);
    fireEvent.click(button("Use team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, lead: "neon", limit: 3, workers: [opus, sonnet, ASTRA] });
  });

  it("keeps Gemini available without partner access and requires removal of a stale Claude pin", async () => {
    const select = await open({ ...teamDefaults, lead: "astra", workers: [opus, NEON] }, {
      ...google, models: google.models.filter((m) => m.value === NEON), claudeLimits: [],
    });
    expect(screen.queryByText(/Claude remaining/)).toBeNull();
    expect(button("Save team").hasAttribute("disabled")).toBe(true);
    fireEvent.click(button(/Remove unavailable model/));
    fireEvent.click(button("Save team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, lead: "astra", limit: 1, workers: [NEON] });
  });

  it("never borrows Gemini quota when Antigravity omits Claude usage", async () => {
    await open(null, { ...google, claudeLimits: [] });
    expect(screen.getByText(/Claude quota unavailable/)).toBeTruthy();
    expect(screen.getByText(/Gemini remaining/).textContent).toContain("91%");
  });

  it("permits an explicit automatic Astra fallback during an Antigravity outage and keeps the warning", async () => {
    const select = await open(null, down, [astra, sol]);
    expect(button("Use team").hasAttribute("disabled")).toBe(true);
    fireEvent.click(screen.getByRole("checkbox", { name: /Allow Astra/ }));
    expect(screen.getByText(/Astra will lead/)).toBeTruthy();
    expect(screen.getByText(/Antigravity discovery failed/)).toBeTruthy();
    fireEvent.click(button("Choose models"));
    fireEvent.click(checkbox(sol.value));
    expect(button("Use team").hasAttribute("disabled")).toBe(true);
    fireEvent.click(button("Automatic"));
    fireEvent.click(button("Use team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, fallback: true });
  });

  it("allows an existing fallback configuration to be saved when the Google catalog is empty", async () => {
    const team = { ...teamDefaults, fallback: true, roleIds: ["R0002"] };
    const select = await open(team, { ...down, error: null }, [astra, sol]);
    fireEvent.click(button("Save team"));
    expect(select).toHaveBeenCalledWith(team);
  });

  it.each([
    { reason: "Astra alone", models: [astra] },
    { reason: "invalid model ID", models: [astra, { ...sol, value: "gpt-" }] },
    { reason: "Astra without XHigh", models: [sol, { ...astra, supportedEffortLevels: ["medium"] }] },
  ])("blocks fallback without both an XHigh lead and a separate specialist ($reason)", async ({ models }) => {
    await open({ ...teamDefaults, fallback: true }, down, models);
    expect(button("Save team").hasAttribute("disabled")).toBe(true);
    expect(screen.queryByText(/Astra will lead/)).toBeNull();
  });

  it("respects exhausted Gemini allowance even when Neon is still listed", async () => {
    const team = { ...teamDefaults, fallback: true };
    const select = await open(team, { ...google, limits: [{ name: "Weekly", remaining: 0, reset: null }] }, [astra, sol]);
    expect(screen.getByText(/Astra will lead/)).toBeTruthy();
    fireEvent.click(button("Save team"));
    expect(select).toHaveBeenCalledWith(team);
  });

  it("accepts Neon and Claude without GPT in both automatic and pinned teams", async () => {
    const select = await open(null, google, []);
    expect(screen.getByText("0 GPT · 1 Gemini · 2 Claude")).toBeTruthy();
    expect(button("Use team").hasAttribute("disabled")).toBe(false);
    fireEvent.click(button("Choose models"));
    fireEvent.click(checkbox(opus));
    fireEvent.click(button("Use team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, workers: [opus], limit: 1 });
  });

  it("rejects a saved exhausted specialist but permits removal and prevents a new pin", async () => {
    const select = await open({ ...teamDefaults, workers: [opus] }, { ...google, claudeLimits: [{ name: "Weekly", remaining: 0, reset: null }] });
    expect(screen.getByText(/Claude remaining/).textContent).toContain("0% · Check your plan");
    expect(button("Save team").hasAttribute("disabled")).toBe(true);
    expect(checkbox(sonnet).disabled).toBe(true);
    fireEvent.click(checkbox(opus));
    expect(checkbox(opus).disabled).toBe(true);
    fireEvent.click(checkbox(ASTRA));
    fireEvent.click(button("Save team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, limit: 1, workers: [ASTRA] });
  });

  it("does not count an automatic Astra or another Neon effort as a separate specialist", async () => {
    await open(null, { ...google, models: [...google.models, { value: "gemini-4-neon-high", displayName: "Neon High" }],
      claudeLimits: [{ name: "Weekly", remaining: 0, reset: null }] }, [astra]);
    expect(button("Use team").hasAttribute("disabled")).toBe(true);
    expect(screen.getByText(/No available specialists/)).toBeTruthy();
  });

  it("starts automatic teams under Neon and accepts roles, opt-in fallback and a call limit", async () => {
    const select = await open();
    expect(button(/^Neon XHigh/).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByLabelText<HTMLSelectElement>("Maximum specialists").value).toBe("6");
    fireEvent.click(button("Role directory"));
    fireEvent.change(screen.getByLabelText("Directory size"), { target: { value: "1000" } });
    fireEvent.change(screen.getByLabelText("Find a role"), { target: { value: "R1000" } });
    fireEvent.click(screen.getByRole("checkbox", { name: /Reliability.*R1000/ }));
    fireEvent.click(button("Use selected roles"));
    expect(button("Remove role R1000")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Advisor call budget"), { target: { value: "9" } });
    fireEvent.click(screen.getByRole("checkbox", { name: /Allow Astra/ }));
    fireEvent.click(button("Use team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, roleIds: ["R1000"], maxCalls: 9, fallback: true });
  });

  it("requires an explicit replacement for unavailable effort and filters nested orchestrators", async () => {
    const preset = "gemini-pro-orchestrator-high";
    const select = await open({ ...teamDefaults, workers: [ASTRA], efforts: { [ASTRA]: "ultra" } },
      { ...google, models: [...google.models, { value: preset, displayName: "Nested" }] });
    expect(button("Save team").hasAttribute("disabled")).toBe(true);
    expect(screen.queryByRole("checkbox", { name: preset })).toBeNull();
    fireEvent.change(screen.getByLabelText("Effort for " + ASTRA), { target: { value: "medium" } });
    fireEvent.click(button("Save team"));
    expect(select).toHaveBeenCalledWith({ ...teamDefaults, limit: 1, workers: [ASTRA], efforts: { [ASTRA]: "medium" } });
  });
});
