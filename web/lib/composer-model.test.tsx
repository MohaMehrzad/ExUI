import { act, cleanup, renderHook } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, expect, it } from "vitest";
import { ASTRA, NEON, directChat, teamDefaults } from "@/lib/agent-team";
import { changesModel, useComposerModel } from "@/lib/composer-model";

afterEach(() => {
  cleanup();
  localStorage.clear();
});

it("does not save a late native model acknowledgement over a newer pick or reset", async () => {
  const client = new QueryClient();
  client.setQueryData(["agent-team"], { google: { installed: true, models: [{ value: NEON }], limits: [], claudeLimits: [], error: null } });
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  const sol = "gpt-6.2-sol";
  const models = [
    { value: sol, displayName: "Sol", supportedEffortLevels: ["low", "high"] },
    { value: ASTRA, displayName: "Astra", supportedEffortLevels: ["xhigh", "ultra"] },
  ];
  const { result, unmount } = renderHook(() => useComposerModel("live", true, models, true, sol), { wrapper });
  for (const reset of [false, true]) {
    const held = Promise.withResolvers<void>();
    let pending!: Promise<void>;
    act(() => { pending = result.current.choose(sol, () => held.promise); });
    expect(result.current.changingSettings).toBe(true);
    expect(() => result.current.forTurn("Review")).toThrow("finish applying");
    await act(async () => {
      if (reset) result.current.executor.reset();
      else await result.current.choose(ASTRA, () => {});
    });
    await act(async () => { held.resolve(); await pending; });
    expect(result.current.changingSettings).toBe(false);
    expect(result.current.executor.id).toBe(reset ? NEON : ASTRA);
    expect(changesModel(result.current.forTurn("Review"))).toEqual(directChat(reset ? NEON : ASTRA, reset ? null : "xhigh"));
  }
  unmount();
  client.clear();
});

it("keeps the Changes workspace under team ownership without forwarding any advisor sharing options", () => {
  const workspace = { model: ASTRA, effort: "ultra" };
  expect(changesModel({ ...teamDefaults, workers: ["gpt-5"], shareChanges: true, shareMentions: true, workspace }))
    .toEqual({ lead: "neon", limit: 1, workers: [], shareMentions: false, workspaceOnly: true, workspace });
  expect(changesModel()).toBeUndefined();
});

it("persists only a confirmed effort, with separate Home and conversation settings", async () => {
  const client = new QueryClient();
  client.setQueryData(["agent-team"], { google: { installed: false, models: [], limits: [], claudeLimits: [], error: null } });
  client.setQueryData(["agent-team-preview"], null);
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  const sol = "gpt-6.2-sol";
  const models = [
    { value: sol, displayName: "Sol", supportedEffortLevels: ["low", "high"] },
    { value: ASTRA, displayName: "Astra", supportedEffortLevels: ["xhigh", "ultra"] },
  ];
  const mount = (id: string) => renderHook(() => useComposerModel(id, true, models), { wrapper });
  const home = mount("home");
  expect(home.result.current.nativeSolo).toBeNull();
  await act(async () => {
    await home.result.current.tuneNative(ASTRA, "ultra", () => {});
  });
  expect(home.result.current.nativeSolo).toBe(ASTRA);
  expect(home.result.current.nativeEffort).toBe("ultra");
  act(() => home.result.current.inherit("chat"));
  const chat = mount("chat");
  expect(chat.result.current.nativeEffort).toBe("ultra");
  await act(async () => {
    await expect(chat.result.current.tuneNative(ASTRA, "xhigh", () => Promise.reject(new Error("denied")))).rejects.toThrow("denied");
  });
  expect(chat.result.current.changingSettings).toBe(false);
  expect(chat.result.current.nativeEffort).toBe("ultra");
  const held = Promise.withResolvers<void>();
  let stale!: Promise<void>;
  act(() => { stale = chat.result.current.tuneNative(ASTRA, "xhigh", () => held.promise); });
  expect(() => chat.result.current.forTurn("Queued draft")).toThrow("finish applying");
  await act(async () => { await chat.result.current.choose(sol, () => {}); });
  await act(async () => { held.resolve(); await stale; });
  expect(chat.result.current.nativeSolo).toBe(sol);
  expect(chat.result.current.nativeEffort).toBeUndefined();
  await act(async () => { await chat.result.current.tuneNative(sol, "high", () => {}); });
  chat.unmount();
  const reopened = mount("chat");
  expect(reopened.result.current.nativeEffort).toBe("high");
  await act(async () => { await reopened.result.current.tuneNative(sol, null, () => {}); });
  expect(reopened.result.current.nativeEffort).toBeNull();
  expect(home.result.current.nativeEffort).toBe("ultra");
  reopened.unmount();
  home.unmount();
  client.clear();
});
