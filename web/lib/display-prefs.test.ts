import { afterEach, describe, expect, it, vi } from "vitest";
import { displayPrefsScript, followDisplayPrefsFromOtherTabs, readDisplayPref, setDisplayPref } from "@/lib/display-prefs";

const html = () => document.documentElement.dataset;
// The pre-paint script is a string the browser runs before React; run it the same way.
const runScript = () => new Function(displayPrefsScript)();

afterEach(() => {
  localStorage.clear();
  for (const k of ["glass", "density", "codeSize", "codeWidth"]) delete html()[k];
  vi.restoreAllMocks();
});

describe("display preferences", () => {
  it("the pre-paint script sets every attribute, with defaults when nothing is saved", () => {
    runScript();
    expect({ ...html() }).toMatchObject({ glass: "auto", density: "comfortable", codeSize: "m", codeWidth: "wide" });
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

  it("follows a change made in another tab", () => {
    const stop = followDisplayPrefsFromOtherTabs();
    window.dispatchEvent(new StorageEvent("storage", { key: "exui-code-width", newValue: "full" }));
    window.dispatchEvent(new StorageEvent("storage", { key: "exui-density", newValue: "bogus" }));
    stop();
    expect(html().codeWidth).toBe("full");
    expect(html().density).toBe("comfortable");
  });
});
