"use client";

import { Keyboard, Monitor, Moon, Sun } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { CodeBlock } from "@/components/code-block";
import { PageHeader, Row, Section, Segmented, Toggle } from "@/components/control/kit";
import { NOTIFY_KEY } from "@/components/providers";
import { SINGLE_KEYS_KEY, useShortcutSheet } from "@/components/shell/shortcuts";
import { Button } from "@/components/ui";
import { useClientValue, useStoredValue, writeStorage } from "@/lib/client-values";
import { setDisplayPref } from "@/lib/display-prefs";
import { CODE_SIZES, CODE_WIDTHS, DENSITIES, GLASS } from "@/lib/reading-options";
import { setTheme } from "@/lib/theme";
import { useDisplayPref } from "@/lib/use-display-pref";
import { PUSH_KEY, disablePush, enablePush, pushState, pushSupport, sendTestPush } from "@/lib/push";
import { errorMessage, toast } from "@/lib/toast";

const SAMPLE = `export function total(items: { price: number; qty: number }[]) {
  return items.reduce((sum, i) => sum + i.price * i.qty, 0);
}`;

export default function Appearance() {
  const theme = useDisplayPref("themeChoice");
  const glass = useDisplayPref("glass");
  const density = useDisplayPref("density");
  const codeSize = useDisplayPref("codeSize");
  const codeWidth = useDisplayPref("codeWidth");
  const singleKeys = useStoredValue(SINGLE_KEYS_KEY) !== "off";
  const notifyStored = useStoredValue(NOTIFY_KEY) === "1";
  const permission = useClientValue(() => (typeof Notification === "undefined" ? "unsupported" : Notification.permission), "default");
  const notify = notifyStored && permission === "granted";
  const toggleNotify = async () => {
    if (notify) {
      writeStorage(NOTIFY_KEY, "0");
      return;
    }
    try {
      const perm = await Notification.requestPermission();
      writeStorage(NOTIFY_KEY, perm === "granted" ? "1" : "0");
      if (perm === "denied") toast.error("Notifications are blocked", "Allow notifications for ExUI in your browser settings.");
    } catch (error) {
      toast.error("Couldn’t enable notifications", errorMessage(error));
    }
  };
  return (
    <>
      <PageHeader title="Appearance" description="Choose how ExUI looks and feels on this device." />
      <Section title="Theme and surfaces">
        <Row title="Theme">
          <Segmented
            lens
            label="Theme"
            value={theme}
            onChange={setTheme}
            options={[
              { value: "light", label: <><Sun className="size-3.5" aria-hidden /> Light</> },
              { value: "dark", label: <><Moon className="size-3.5" aria-hidden /> Dark</> },
              { value: "system", label: <><Monitor className="size-3.5" aria-hidden /> System</> },
            ]}
          />
        </Row>
        <Row
          title="Liquid Glass"
          description="Auto follows your device’s transparency setting. Choose Liquid for the clearest view, Frosted for more blur or Solid to turn glass off."
        >
          <Segmented lens label="Glass" value={glass} onChange={(v) => setDisplayPref("glass", v)} options={GLASS} />
        </Row>
      </Section>

      <Section title="Reading code" description="For code, diffs, tool output and the terminal.">
        <Row title="Code size">
          <Segmented lens label="Code size" value={codeSize} onChange={(v) => setDisplayPref("codeSize", v)} options={CODE_SIZES} />
        </Row>
        <Row title="Code width" description="Let code use more space while keeping messages easy to read.">
          <Segmented lens label="Code width" value={codeWidth} onChange={(v) => setDisplayPref("codeWidth", v)} options={CODE_WIDTHS} />
        </Row>
        <Row title="Spacing" description="Compact fits more of the conversation on screen.">
          <Segmented lens label="Spacing" value={density} onChange={(v) => setDisplayPref("density", v)} options={DENSITIES} />
        </Row>
        <div className="py-3.5">
          <CodeBlock code={SAMPLE} lang="ts" />
        </div>
      </Section>

      <Section title="Keyboard">
        <Row title="Single-letter shortcuts" description="Press j or k to move between messages, [ or ] for tool calls, c to write and ? for all shortcuts. You can turn these off for voice control or a screen reader." htmlFor="single-keys">
          <Toggle id="single-keys" label="Single-letter shortcuts" checked={singleKeys} onChange={(on) => writeStorage(SINGLE_KEYS_KEY, on ? "on" : "off")} />
        </Row>
        <Row title="All shortcuts">
          <Button onClick={() => useShortcutSheet.getState().setOpen(true)}>
            <Keyboard className="size-4" aria-hidden /> Show shortcuts
          </Button>
        </Row>
      </Section>

      <Section title="This device">
        <Row
          title="Notifications while open"
          description={
            permission === "denied"
              ? "Blocked in your browser settings. Allow notifications for this site to turn them on."
              : permission === "unsupported"
                ? "This browser doesn't support notifications. On iPhone, add ExUI to your Home Screen first."
                : "While ExUI is open in another tab or window: tell me when Codex needs input or finishes."
          }
        >
          <Button onClick={toggleNotify} variant={notify ? "secondary" : "primary"} disabled={permission === "denied" || permission === "unsupported"}>
            {notify ? "Turn off" : "Turn on"}
          </Button>
        </Row>
        <PushRow />
        <Row title="Install as an app" description="Safari: File → Add to Dock. iPhone: Share → Add to Home Screen. Chrome: the install icon in the address bar." />
      </Section>
    </>
  );
}

/**
 * Push notifications: from the Mac to this device even while ExUI is closed. "Needs you" waits
 * 20 seconds first (answer at the Mac and the phone stays quiet); "finished" is for turns over a
 * minute. The message is encrypted for this device; Apple's or Google's push service only relays it.
 */
function PushRow() {
  const qc = useQueryClient();
  const support = useClientValue(pushSupport, "unsupported");
  const { data, isLoading, isError } = useQuery({ queryKey: ["push"], queryFn: pushState, enabled: support === "ok" });
  const [busy, setBusy] = useState<"toggle" | "test" | null>(null);
  const enabledHere = useStoredValue(PUSH_KEY) === "1";
  const on = !!data?.subscribed && enabledHere;
  const cleanup = !!data?.needsCleanup || (!!data?.subscribed && !on);
  const toggle = async () => {
    setBusy("toggle");
    try {
      if (on || cleanup) await disablePush();
      else await enablePush();
      toast.success(on || cleanup ? "Push notifications are off on this device" : "Push notifications are on");
    } catch (e) {
      toast.error("Couldn't change push notifications", errorMessage(e));
    } finally {
      await qc.invalidateQueries({ queryKey: ["push"] });
      setBusy(null);
    }
  };
  const test = async () => {
    setBusy("test");
    try {
      await sendTestPush();
      toast.success("Test sent", { description: "It shows when this window isn't in front." });
    } catch (e) {
      toast.error("The test didn't go out", errorMessage(e));
    } finally {
      setBusy(null);
    }
  };
  const description =
    support === "needs-install"
      ? "On iPhone and iPad, push works in the Home Screen app: Share → Add to Home Screen, then turn it on there."
      : support === "unsupported"
        ? "This browser can't receive push notifications here (they need HTTPS through Tailscale, or localhost)."
        : "Even when ExUI is closed: when Codex needs you (after 20 seconds, so answering at the Mac stays quiet) and when a long task finishes. Encrypted for this device; Apple's or Google's push service only passes it on.";
  return (
    <Row title="Push notifications" description={cleanup ? "Push is out of sync. Finish turning it off before enabling it again." : isError ? "Couldn’t verify push. In-page notifications remain available." : description}>
      {support === "ok" && (
        <div className="flex flex-wrap items-center gap-2">
          {on && (
            <Button variant="ghost" onClick={test} loading={busy === "test"} disabled={busy !== null}>
              Send a test
            </Button>
          )}
          <Button onClick={toggle} variant={on || cleanup ? "secondary" : "primary"} loading={busy === "toggle" || isLoading} disabled={busy !== null || isLoading}>
            {cleanup ? "Retry turn off" : on ? "Turn off" : "Turn on"}
          </Button>
        </div>
      )}
    </Row>
  );
}
