import { afterEach, expect, it, vi } from "vitest";
import { api } from "@/lib/api";
import { disablePush, pushState, PUSH_KEY } from "@/lib/push";

function browser(getSubscription: () => Promise<unknown>) {
  vi.stubGlobal("Notification", { permission: "granted" });
  localStorage.setItem(PUSH_KEY, "1");
  Object.defineProperty(navigator, "serviceWorker", {
    configurable: true,
    value: { getRegistration: async () => ({ pushManager: { getSubscription } }) },
  });
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
  Reflect.deleteProperty(navigator, "serviceWorker");
});

it.each(["default", "denied"])("skips passive browser lookup with %s permission and flags stale Mac state", async (permission) => {
  const lookup = vi.fn(async () => null);
  browser(lookup);
  vi.stubGlobal("Notification", { permission });
  vi.spyOn(api, "get").mockResolvedValueOnce({ subscribed: false }).mockResolvedValueOnce({ subscribed: true });
  expect(await pushState()).toEqual({ subscribed: false, needsCleanup: false });
  expect(localStorage.getItem(PUSH_KEY)).toBe("0");
  expect(await pushState()).toEqual({ subscribed: false, needsCleanup: true });
  expect(lookup).not.toHaveBeenCalled();
  // An explicit request must still try both sides.
  const remove = vi.spyOn(api, "del").mockResolvedValueOnce(undefined);
  await disablePush();
  expect(lookup).toHaveBeenCalledOnce();
  expect(remove).toHaveBeenCalledOnce();
});

it("only suppresses duplicate alerts for an allowed subscription matching this device", async () => {
  browser(async () => ({ endpoint: "abc" }));
  vi.spyOn(api, "get")
    .mockResolvedValueOnce({ subscribed: true, endpointHash: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" })
    .mockResolvedValueOnce({ subscribed: true, endpointHash: "different device" });
  expect(await pushState()).toEqual({ subscribed: true, needsCleanup: false });
  expect(localStorage.getItem(PUSH_KEY)).toBe("1");
  expect(await pushState()).toEqual({ subscribed: false, needsCleanup: true });
  expect(localStorage.getItem(PUSH_KEY)).toBe("0");
});

it("restores in-page alerts on browser unsubscribe even when the server is offline", async () => {
  let active = true;
  const sub = { unsubscribe: async () => { active = false; return true; } };
  browser(async () => active ? sub : null);
  vi.spyOn(api, "del").mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce(undefined);
  await expect(disablePush()).rejects.toThrow("offline");
  expect(active).toBe(false);
  expect(localStorage.getItem(PUSH_KEY)).toBe("0");
  vi.spyOn(api, "get").mockResolvedValueOnce({ subscribed: true }).mockResolvedValueOnce({ subscribed: false });
  expect(await pushState()).toEqual({ subscribed: false, needsCleanup: true });
  await disablePush();
  expect(await pushState()).toEqual({ subscribed: false, needsCleanup: false });
});

it("still removes the server subscription if the browser refuses", async () => {
  browser(async () => ({ unsubscribe: async () => false }));
  const del = vi.spyOn(api, "del").mockResolvedValueOnce(undefined);
  await expect(disablePush()).rejects.toThrow(/browser/);
  expect(del).toHaveBeenCalledOnce();
  expect(localStorage.getItem(PUSH_KEY)).toBe("0");
});

it("ignores an earlier state query that finishes after disable", async () => {
  browser(async () => ({ endpoint: "abc", unsubscribe: async () => true }));
  let release!: (value: unknown) => void;
  vi.spyOn(api, "get").mockReturnValue(new Promise((resolve) => { release = resolve; }));
  vi.spyOn(api, "del").mockResolvedValueOnce(undefined);
  const slow = pushState();
  await disablePush();
  release({ subscribed: true, endpointHash: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" });
  await slow;
  expect(localStorage.getItem(PUSH_KEY)).toBe("0");
});
