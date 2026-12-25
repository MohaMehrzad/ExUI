import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TranscriptActionsContext } from "@/features/chat/transcript-actions";
import { TeamAnswer, TeamProgress } from "@/features/session/team-report";
import { ASTRA, teamDefaults } from "@/lib/agent-team";
import { api } from "@/lib/api";
import type { TeamRun } from "@/lib/types";

const worker: TeamRun["agents"][number] = {
  id: "T1", model: "gpt-6.2-sol", role: "coding", department: "Engineering", roleId: "R0032",
  task: "Check the example", reason: "Matches the language", attempts: 2, queueMs: 23, tokens: 14,
  requestedEffort: "high", effort: "medium", evidence: ["Examined the sample"], digest: "digest-1",
  state: "done", output: "全文".repeat(35000) + "FINAL", elapsedMs: 321, used: true, helpful: null,
};
const run: TeamRun = {
  revision: 1, clientUuid: "request", options: { ...teamDefaults, lead: "astra" }, requestedLead: "neon", phase: "partial",
  executor: ASTRA, prompt: "Review", plan: "Plan", sharedFiles: [], memory: ["n1"], calls: 7, warnings: [],
  agents: [
    worker,
    { ...worker, id: "T2", department: "Quality", roleId: "R0044", role: "review", dependsOn: ["T1"],
      task: "Verify the example", state: "blocked", evidence: undefined, output: "Missing dependency", used: false },
  ],
  answer: "Final", handoff: "Final", turnId: "turn", messageId: "answer", startedAt: 1, finishedAt: 900,
};

const button = (name: string | RegExp) => screen.getByRole("button", { name });

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe("team progress and review", () => {
  it("tracks running, waiting, retrying and blocked work separately as events arrive", () => {
    const active: TeamRun = {
      ...run, phase: "delegating", finishedAt: null, agents: [{ ...worker, state: "running" },
        { ...run.agents[1]!, state: "waiting" }],
    };
    const view = render(<TeamProgress run={active} />);
    expect(screen.getByText("1 active · 0/2")).toBeTruthy();
    fireEvent.click(button(/View team details/));
    expect(screen.queryByText(/Call timeline/)).toBeNull();
    const metric = (label: string) => within(screen.getByRole("region", { name: "Team overview" }))
      .getByText(label).nextElementSibling?.textContent;
    expect(metric("Active")).toBe("1");
    expect(metric("Queued")).toBe("1");
    view.rerender(<TeamProgress run={{ ...active, agents: [{ ...worker, state: "retrying" }, run.agents[1]!] }} />);
    expect(metric("Active")).toBe("0");
    expect(metric("Retrying")).toBe("1");
    expect(metric("Blocked")).toBe("1");
    expect(metric("Done")).toBe("0");
    fireEvent.click(button(/Inspect blocked/));
    expect(screen.queryByText("Check the example")).toBeNull();
    expect(screen.getByText("Verify the example")).toBeTruthy();
    view.rerender(<TeamProgress run={run} />);
    expect(metric("Done")).toBe("1");
  });

  it("preserves call order through retries and distinguishes delivery from task outcomes", async () => {
    const live: TeamRun = {
      ...run, phase: "reviewing", finishedAt: null, options: { ...run.options, roleIds: ["R0032"] },
      receipts: [
        { taskId: "plan", model: ASTRA, state: "returned", effort: "xhigh", tokens: 18, queueMs: 0, elapsedMs: 450 },
        { taskId: "T1", model: "gemini-4-carbon-low", state: "failed", effort: "low", elapsedMs: 12500, error: "Agent timed out after three minutes." },
        { taskId: "T1", model: worker.model, state: "returned", effort: "medium", effectiveEffort: "medium", tokens: 14, outputBytes: 390 },
        { taskId: "T2", model: worker.model, state: "returned", effort: "high", outputBytes: 50 },
        { taskId: "synthesis", model: ASTRA, state: "stopped", effort: "xhigh" },
        { taskId: "synthesis", model: ASTRA, state: "reserved", effort: "xhigh" },
      ],
    };
    render(<TeamProgress run={live} />);
    fireEvent.click(button(/View team details/));
    expect(screen.queryByRole("list", { name: "Calls in dispatch order" })).toBeNull();
    fireEvent.click(screen.getByText("Call timeline"));
    const timeline = await screen.findByRole("list", { name: "Calls in dispatch order" });
    const rows = within(timeline).getAllByRole("listitem");
    expect(rows).toHaveLength(6);
    expect(rows[0]?.textContent).toContain("plan · Lead planning");
    expect(rows[0]?.textContent).toContain("Queue 0s");
    expect(rows[1]?.textContent).toContain("failed");
    expect(rows[1]?.textContent).toContain("gemini-4-carbon-low");
    expect(rows[1]?.textContent).toContain("Effort · low · Confirmed · Unknown");
    expect(rows[1]?.textContent).toContain("Elapsed 12.5s");
    expect(rows[1]?.textContent).toContain("Agent timed out after three minutes.");
    expect(rows[2]?.textContent).toContain("Attempt 2");
    expect(rows[2]?.textContent).toContain(worker.model);
    expect(rows[2]?.textContent).toContain("Effort · medium · Confirmed · medium");
    expect(rows[3]?.textContent).toContain("T2 · Critique");
    expect(rows[3]?.textContent).toContain("returned");
    expect(screen.getByText(/confirms delivery only/)).toBeTruthy();
    expect(button(/Inspect blocked or failed tasks \(1\)/)).toBeTruthy();
    expect(rows[4]?.textContent).toContain("synthesis · Lead synthesis");
    expect(rows[5]?.textContent).toContain("reserved");
    expect(screen.getByText("Reported tokens · 32 across 2 of 7 calls")).toBeTruthy();
    expect(screen.getByText("Output bytes · 440 across 2 of 7 calls")).toBeTruthy();
    expect(screen.getByText("Showing 6 of 7 recorded calls.")).toBeTruthy();
    expect(timeline.textContent).not.toContain("%");
    fireEvent.click(screen.getByText("Check the example"));
    await screen.findByText("R0032 · Engineering · Implementer · Approvals");
  });

  it("follows cross-department dependencies and rates only the complete task of a repeated model", async () => {
    const post = vi.spyOn(api, "post").mockResolvedValue({ ...run, revision: 2 });
    const scroll = vi.fn();
    const descriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollIntoView");
    Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: scroll });
    try {
      render(<QueryClientProvider client={new QueryClient()}>
        <TranscriptActionsContext.Provider value={{ teamSessionId: "test" }}>
          <TeamAnswer run={run} text="Reviewed answer" original="Original answer" />
        </TranscriptActionsContext.Provider>
      </QueryClientProvider>);
      fireEvent.click(button(/Team report/));
      expect(screen.getByText("Astra 6.3 took over from Neon XHigh.")).toBeTruthy();
      expect(screen.getByText("Advisor calls · 7 of 16")).toBeTruthy();
      expect(screen.getByText("Project memory · n1")).toBeTruthy();
      fireEvent.click(button(/^Quality/));
      expect(screen.queryByText("Check the example")).toBeNull();
      fireEvent.click(screen.getByText("Verify the example"));
      await screen.findByText("Missing dependency");
      expect(screen.queryByRole("button", { name: "Helpful" })).toBeNull();
      fireEvent.click(button("T1 · coding · done"));
      const vote = await screen.findByRole("button", { name: "Helpful" });
      expect(screen.getByText("R0032 · Engineering · Implementer")).toBeTruthy();
      expect(scroll).toHaveBeenCalled();
      expect(screen.getByText(/FINAL$/).textContent).toBe(worker.output);
      expect(screen.getAllByText(/Effort requested · high · Sent · medium · Confirmed · Unknown/).length).toBeGreaterThan(0);
      fireEvent.click(vote);
      await waitFor(() => expect(post).toHaveBeenCalledWith("/api/sessions/test/team-rating", {
        taskId: "T1", turnId: "turn", messageId: "answer", model: worker.model, helpful: true,
      }));
    } finally {
      if (descriptor) Object.defineProperty(HTMLElement.prototype, "scrollIntoView", descriptor);
      else Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
    }
  });

  it("displays completed request_changes reviews as review findings instead of blocked tasks", async () => {
    const critique: TeamRun = {
      ...run,
      warnings: ["A reviewer requested changes. Its findings reached the workspace alongside the accepted reports."],
      agents: [
        worker,
        {
          ...worker,
          id: "T2",
          model: "claude-opus-5-5-high",
          department: "Quality",
          roleId: "R0044",
          role: "review",
          stage: "review",
          dependsOn: ["T1"],
          task: "Audit T1",
          state: "blocked",
          evidence: ["Subjective wording in TC-1"],
          output: "Tighten TC-1 to a binary check.",
          used: false,
        },
      ],
    };
    render(<QueryClientProvider client={new QueryClient()}>
      <TranscriptActionsContext.Provider value={{ teamSessionId: "test" }}>
        <TeamAnswer run={critique} text="Reviewed answer" original="Original answer" />
      </TranscriptActionsContext.Provider>
    </QueryClientProvider>);
    const reportBtn = button(/Team report/);
    expect(reportBtn.textContent).toContain("1 done · 1 requested changes");
    expect(reportBtn.textContent).toContain("Review findings");
    expect(reportBtn.textContent).not.toContain("Partial result");
    fireEvent.click(reportBtn);
    const metric = (label: string) => within(screen.getByRole("region", { name: "Team overview" }))
      .getByText(label).nextElementSibling?.textContent;
    expect(metric("Blocked")).toBe("0");
    expect(screen.getByText("Changes requested")).toBeTruthy();
    expect(screen.getByRole("region", { name: "Review findings" })).toBeTruthy();
    expect(button(/Inspect review findings \(1\)/)).toBeTruthy();
    fireEvent.click(screen.getByText("Audit T1"));
    await screen.findByText("Tighten TC-1 to a binary check.");
    expect(screen.getByRole("heading", { name: "Review findings", level: 4 })).toBeTruthy();
  });

  it("shows direct solo failure and stop labels without calling them team failures", () => {
    const soloFailed: TeamRun = {
      ...run,
      options: { ...teamDefaults, limit: 1, workspaceOnly: true, directChat: true, workspace: { model: ASTRA, effort: "xhigh" } },
      phase: "failed",
      agents: [],
      turnId: null,
      messageId: null,
      finishedAt: 100,
    };
    const view = render(<TeamProgress run={soloFailed} />);
    expect(screen.getByRole("status").textContent).toBe("GPT-6.3-Astra · Failed");
    view.rerender(<TeamProgress run={{ ...soloFailed, phase: "stopped" }} />);
    expect(screen.getByRole("status").textContent).toBe("GPT-6.3-Astra · Stopped");
  });
});
