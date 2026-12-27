import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { useJobRunner } from "@/features/control/jobs";
import { api } from "@/lib/api";
import { useControlEvents, usePlugins } from "@/lib/control/queries";
import type { JobInfo } from "@/lib/types";
import { socket } from "@/lib/ws";

const key = ["control", "jobs"];
const running: JobInfo = {
  id: "j1", kind: "install", title: "Installation", status: "running",
  startedAt: 1, finishedAt: null, result: null, error: null, log: [],
};
const done: JobInfo = { ...running, status: "succeeded", finishedAt: 2, log: ["complete"] };
const clients: QueryClient[] = [];
afterEach(() => {
  cleanup();
  clients.splice(0).forEach((qc) => qc.clear());
  vi.restoreAllMocks();
});

function harness() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  clients.push(client);
  client.setQueryData(key, { jobs: [] });
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  const { result } = renderHook(() => { useControlEvents(); return useJobRunner(); }, { wrapper });
  const event = (job: JobInfo) => act(() => socket.jobListeners.forEach((fn) => fn(job)));
  const jobs = () => client.getQueryData<{ jobs: JobInfo[] }>(key)?.jobs;
  return { client, result, jobs, event, wrapper };
}

for (const method of ["start", "run"] as const) {
  it(method + " never replaces an earlier completion with the starting response", async () => {
    const { event, jobs, result } = harness();
    const reply = Promise.withResolvers<{ job: JobInfo }>();
    const req = () => reply.promise;
    const operation = method === "start" ? result.current.start(req) : result.current.run("Install", req);
    event(done);
    expect(jobs()).toEqual([done]);
    await act(async () => {
      reply.resolve({ job: running });
      expect(await operation).toEqual(method === "start" ? done : true);
    });
    event(running);
    expect(jobs()).toEqual([done]);
    expect(result.current.job).toEqual(done);
  });
}

it("reconciles a stale HTTP poll with completion and a new start during the request", async () => {
  const { client, event, jobs, result } = harness();
  const reply = Promise.withResolvers<{ jobs: JobInfo[] }>();
  vi.spyOn(api, "get").mockReturnValue(reply.promise);
  event(running);
  const poll = client.refetchQueries({ queryKey: key });
  const second = { ...running, id: "j2", startedAt: 3 };
  await act(async () => { await result.current.start(async () => ({ job: second })); });
  event(done);
  await act(async () => { reply.resolve({ jobs: [running] }); await poll; });
  expect(jobs()).toEqual([second, done]);
  expect(result.current.job).toEqual(second);
});

it("repairs a missed terminal update after reconnect and refreshes dependent data", async () => {
  const { client, jobs, result } = harness();
  const pluginKey = ["control", "plugins", true];
  client.setQueryData(pluginKey, {});
  await act(async () => { await result.current.start(async () => ({ job: running })); });
  const request = vi.spyOn(api, "get").mockResolvedValue({ jobs: [done] });
  act(() => socket.helloListeners.forEach((fn) => fn({ buildId: "build", device: "test", live: [] })));
  await waitFor(() => expect(result.current.job).toEqual(done));
  expect(request).toHaveBeenCalledOnce();
  expect(jobs()).toEqual([done]);
  expect(client.getQueryState(pluginKey)?.isInvalidated).toBe(true);
});

it("distinguishes an unavailable server result from a confirmed cancellation", async () => {
  const { client, event, result } = harness();
  await act(async () => { await result.current.start(async () => ({ job: running })); });
  vi.spyOn(api, "get").mockResolvedValue({ jobs: [] });
  await act(async () => { await client.refetchQueries({ queryKey: key }); });
  await waitFor(() => expect(result.current.job?.status).toBe("failed"));
  expect(result.current.job?.error).toContain("no longer available");
  event(running);
  expect(result.current.job?.status).toBe("failed");
  event(done);
  await waitFor(() => expect(result.current.job).toEqual(done));
});

it("records an older response without hiding the latest operation", async () => {
  const { result, jobs, event } = harness();
  const reply = Promise.withResolvers<{ job: JobInfo }>();
  const first = result.current.start(() => reply.promise);
  const second = { ...running, id: "second", startedAt: 3 };
  await act(async () => { await result.current.start(async () => ({ job: second })); });
  event(done);
  await act(async () => { reply.resolve({ job: running }); await first; });
  expect(jobs()).toEqual([second, done]);
  expect(result.current.job).toEqual(second);
});

it("refreshes the catalog when the first observation is a completed job in a poll", async () => {
  const { result, client } = harness();
  const plugins = ["control", "plugins", true];
  client.setQueryData(plugins, {});
  const reply = Promise.withResolvers<{ job: JobInfo }>();
  const operation = result.current.start(() => reply.promise);
  vi.spyOn(api, "get").mockResolvedValue({ jobs: [done] });
  await act(async () => { await client.refetchQueries({ queryKey: key }); });
  expect(client.getQueryState(plugins)?.isInvalidated).toBe(true);
  await act(async () => { reply.resolve({ job: running }); await operation; });
  expect(result.current.job).toEqual(done);
});

it("keeps the last successful operation visible if a later request failed", async () => {
  const { result } = harness();
  const reply = Promise.withResolvers<{ job: JobInfo }>();
  const first = result.current.start(() => reply.promise);
  await expect(result.current.start(async () => { throw new Error("rejected"); })).rejects.toThrow("rejected");
  await act(async () => { reply.resolve({ job: running }); await first; });
  expect(result.current.job).toEqual(running);
});

it("never reopens cleared operations when the reply arrives", async () => {
  const { result, jobs } = harness();
  const reply = Promise.withResolvers<{ job: JobInfo }>();
  const first = result.current.start(() => reply.promise);
  act(() => result.current.clear());
  await act(async () => { reply.resolve({ job: running }); await first; });
  expect(result.current.job).toBeNull();
  expect(jobs()).toEqual([running]);
});

it("uses an already completed response from a repeated start to settle a stale job", async () => {
  const { result, event } = harness();
  event(running);
  await act(async () => { await result.current.start(async () => ({ job: done })); });
  expect(result.current.job).toEqual(done);
});

for (const available of [true, false]) {
  it("discards an initial plugin list held across completion, available=" + available, async () => {
    const { client, event, wrapper } = harness();
    const reply = Promise.withResolvers<{ installed: { id: string }[]; available: [] }>();
    const fresh = { installed: [{ id: "tool@store" }], available: [] };
    const request = vi.spyOn(api, "get").mockReturnValueOnce(reply.promise).mockResolvedValue(fresh);
    const { result } = renderHook(() => usePlugins(available), { wrapper });
    expect(request).toHaveBeenCalledOnce();
    event(done);
    await act(async () => { reply.resolve({ installed: [], available: [] }); await reply.promise; });
    await waitFor(() => expect(result.current.data).toEqual(fresh));
    expect(client.getQueryData(["control", "plugins", available])).toEqual(fresh);
    expect(request).toHaveBeenCalledTimes(2);
  });
}
