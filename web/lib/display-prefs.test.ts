import { afterEach, describe, expect, it, vi } from "vitest";
import { displayPrefsScript, followDisplayPrefsFromOtherTabs, readDisplayPref, setDisplayPref } from "@/lib/display-prefs";

const html = () => document.documentElement.dataset;
// The pre-paint script is a string the browser runs before React; run it the same way.
const runScript = () => new Function(displayPrefsScript)();

afterEach(() => {
  localStorage.clear();
  for (const k of ["glass", "density", "codeSize", "codeWidth", "theme", "themeChoice"]) delete html()[k];
  vi.restoreAllMocks();
});

describe("display preferences", () => {
  it("the pre-paint script sets every attribute, with defaults when nothing is saved", () => {
    runScript();
    expect({ ...html() }).toMatchObject({ themeChoice: "system", glass: "auto", density: "comfortable", codeSize: "m", codeWidth: "wide" });
  });

  it.each(["auto", "glass", "frosted", "solid"] as const)("retains %s from the first frame through hydration", (choice) => {
    setDisplayPref("glass", choice);
    expect(localStorage.getItem("exui-glass")).toBe(choice);
    delete html().glass;
    runScript();
    expect(readDisplayPref("glass")).toBe(choice);
  });

  it("the pre-paint script applies saved values and ignores unknown ones", () => {
    localStorage.setItem("exui-density", "compact");
    localStorage.setItem("exui-code-size", "huge");
    runScript();
    expect(html().density).toBe("compact");
    expect(html().codeSize).toBe("m");
  });

  it("the pre-paint script still sets defaults when storage is unavailable", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("denied");
    });
    runScript();
    expect(html().glass).toBe("auto");
  });

  it("setDisplayPref saves, applies and notifies", () => {
    const heard = vi.fn();
    window.addEventListener("exui-storage", heard);
    setDisplayPref("glass", "solid");
    window.removeEventListener("exui-storage", heard);
    expect(localStorage.getItem("exui-glass")).toBe("solid");
    expect(html().glass).toBe("solid");
    expect(readDisplayPref("glass")).toBe("solid");
    expect(heard).toHaveBeenCalledOnce();
  });

  it("retains the applied choice for controls when the storage quota is full", () => {
    localStorage.setItem("exui-theme", "dark");
    runScript();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
    setDisplayPref("themeChoice", "light");
    setDisplayPref("glass", "solid");
    expect(readDisplayPref("themeChoice")).toBe("light");
    expect(html().theme).toBe("light");
    expect(readDisplayPref("glass")).toBe("solid");
  });

  it("tracks the saved theme and resets all values when another tab clears storage", () => {
    const stop = followDisplayPrefsFromOtherTabs();
    try {
      window.dispatchEvent(new StorageEvent("storage", { key: "exui-theme", newValue: "dark" }));
      expect(html().theme).toBe("dark");
      setDisplayPref("density", "compact");
      window.dispatchEvent(new StorageEvent("storage", { key: null }));
      expect(readDisplayPref("density")).toBe("comfortable");
      expect(readDisplayPref("themeChoice")).toBe("system");
    } finally {
      stop();
    }
  });

  it("follows a change made in another tab", () => {
    const stop = followDisplayPrefsFromOtherTabs();
    window.dispatchEvent(new StorageEvent("storage", { key: "exui-code-width", newValue: "full" }));
    window.dispatchEvent(new StorageEvent("storage", { key: "exui-density", newValue: "bogus" }));
    stop();
    expect(html().codeWidth).toBe("full");
    expect(html().density).toBe("comfortable");
  });
});
