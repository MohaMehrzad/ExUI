/** Keep the app and modal dialogs inside the part of the screen above the
 * software keyboard. A pinch zoom should pan the existing layout instead. */
export function followVisualViewport() {
  const viewport = window.visualViewport;
  if (!viewport) return;
  const root = document.documentElement;
  let frame = 0;

  function clear() {
    if (!root.hasAttribute("data-reduced-viewport")) return;
    root.removeAttribute("data-reduced-viewport");
    root.style.removeProperty("--view-height");
    root.style.removeProperty("--view-offset");
    root.style.removeProperty("--view-bottom");
  }

  const update = () => {
    frame = 0;
    const { height, offsetTop, scale } = viewport;
    const difference = window.innerHeight - height;
    if (Math.abs(scale - 1) > .01 || height < 1 || difference < 2) {
      clear();
      return;
    }

    const top = Math.min(Math.max(0, offsetTop), difference);
    root.style.setProperty("--view-height", height + "px");
    root.style.setProperty("--view-offset", top + "px");
    root.style.setProperty("--view-bottom", (difference - top) + "px");
    root.dataset.reducedViewport = height < 300 ? "short" : height < 520 ? "compact" : "normal";

    const active = document.activeElement;
    if (!(active instanceof HTMLElement) || !active.matches("input, textarea, [contenteditable=true]")) return;
    const scrollArea = active.closest(".start-page, .session-chat, .dialog-body");
    if (scrollArea) {
      // Limit scrolling to the active pane. A global scrollIntoView can move the
      // browser's visual viewport during keyboard animation and trigger a loop.
      const field = active.getBoundingClientRect();
      const bounds = scrollArea.getBoundingClientRect();
      const tools = active.closest(".message-box")?.querySelector(".compose-toolbar")?.getBoundingClientRect();
      const end = tools && tools.bottom - field.top + 8 <= bounds.height ? tools.bottom : field.bottom;
      const clipped = end - Math.min(bounds.bottom, top + height) + 4;
      if (clipped > 0) scrollArea.scrollTop += clipped;
      else if (field.top < bounds.top) scrollArea.scrollTop += field.top - bounds.top - 4;
    }
  };
  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(update);
  };
  viewport.addEventListener("resize", schedule);
  viewport.addEventListener("scroll", schedule);
  window.addEventListener("resize", schedule);
  document.addEventListener("focusin", schedule);
  schedule();
  return () => {
    viewport.removeEventListener("resize", schedule);
    viewport.removeEventListener("scroll", schedule);
    window.removeEventListener("resize", schedule);
    document.removeEventListener("focusin", schedule);
    cancelAnimationFrame(frame);
    clear();
  };
}
