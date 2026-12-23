import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ExuiUpdates } from "@/features/control/exui-updates";
import { api } from "@/lib/api";
import { toast } from "@/lib/toast";

function mount(remote = false) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  client.setQueryData(["me"], { remote });
  render(<QueryClientProvider client={client}><ExuiUpdates /></QueryClientProvider>);
}

const current = {
  currentVersion: "1.2.3",
  enabled: true,
  status: "current",
  channel: "local",
  checkedAt: null,
  detail: null,
  availableVersion: null,
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("ExUI updates", () => {
  it("makes no updater requests from a remote client", () => {
    const get = vi.spyOn(api, "get");
    mount(true);
    expect(screen.getByText(/Open ExUI on your Mac/)).toBeTruthy();
    expect(screen.queryByRole("switch")).toBeNull();
    expect(get).not.toHaveBeenCalled();
  });

  it("allows retry after a failed read and locks both controls on unsupported builds", async () => {
    vi.spyOn(api, "get").mockRejectedValueOnce(new Error("Disconnected")).mockResolvedValue({
      ...current, status: "unavailable", detail: "Development build",
    });
    mount();
    expect((await screen.findByRole("alert")).textContent).toContain("Disconnected");
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await screen.findByText("Development build");
    expect(screen.getByRole("switch").hasAttribute("disabled")).toBe(true);
    expect(screen.getByRole("button", { name: "Check for updates" }).hasAttribute("disabled")).toBe(true);
  });

  it("keeps the confirmed setting when saving fails and reconciles with the server", async () => {
    const get = vi.spyOn(api, "get").mockResolvedValue(current);
    const post = vi.spyOn(api, "post").mockRejectedValue(new Error("Read-only volume"));
    const alert = vi.spyOn(toast, "error").mockReturnValue(0);
    mount();
    const toggle = await screen.findByRole("switch");
    fireEvent.click(toggle);
    await waitFor(() => expect(alert).toHaveBeenCalledWith("Couldn’t change automatic updates", "Read-only volume"));
    expect(post).toHaveBeenCalledWith("/api/control/updates", { action: "configure", enabled: false });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    expect(get).toHaveBeenCalledTimes(2);
  });
});
