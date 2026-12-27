import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useControlDraft } from "@/lib/control/draft";

afterEach(cleanup);

it("retains a revert typed while saving, prevents double submission and rebases only after success", async () => {
  const pending = Promise.withResolvers<{ hash: string }>();
  const request = vi.fn(() => pending.promise);
  const { result, rerender } = renderHook(({ text, hash }) => useControlDraft("file", text, hash), {
    initialProps: { text: "before", hash: "h1" },
  });
  act(() => result.current.set("after"));
  let saving!: Promise<void>;
  act(() => {
    saving = result.current.save(request);
    void result.current.save(request);
    result.current.set("before");
  });
  expect(request).toHaveBeenCalledOnce();
  expect(request).toHaveBeenCalledWith("after", "h1");
  rerender({ text: "after", hash: "h2" });
  await act(async () => { pending.resolve({ hash: "h2" }); await saving; });
  expect(result.current).toMatchObject({ value: "before", dirty: true, saving: false, changed: false });
  const second = vi.fn(async () => ({ hash: "h3" }));
  await act(async () => result.current.save(second));
  expect(second).toHaveBeenCalledWith("before", "h2");
  expect(result.current.dirty).toBe(false);
});

it("keeps the original hash across navigation, stale version loads and failed saves", async () => {
  const useFixture = (project: string) => useControlDraft(project, "shared", "revision-" + project);
  const { result, rerender, unmount } = renderHook(useFixture, { initialProps: "one" });
  const oldLoad = result.current.setIfCurrent;
  act(() => result.current.set("one-draft"));
  expect(oldLoad("saved-history")).toBe(false);
  rerender("two");
  expect(result.current.value).toBe("shared");
  act(() => result.current.set("two-draft"));
  unmount();
  const guard = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(guard);
  expect(guard.defaultPrevented).toBe(true);
  const back = renderHook(() => useControlDraft("one", "external", "external-hash"));
  const failed = vi.fn(async () => { throw new Error("conflict"); });
  await act(async () => { await expect(back.result.current.save(failed)).rejects.toThrow("conflict"); });
  expect(failed).toHaveBeenCalledWith("one-draft", "revision-one");
  expect(back.result.current).toMatchObject({ changed: true, saving: false, value: "one-draft" });
  act(() => back.result.current.discard());
  const other = renderHook(() => useFixture("two"));
  expect(other.result.current.value).toBe("two-draft");
  act(() => other.result.current.discard());
  const clear = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(clear);
  expect(clear.defaultPrevented).toBe(false);
});
