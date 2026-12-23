"use client";

// Sign-in. Two ways in:
//  1. A one-time link from `exui open` (#t=… in the URL fragment, never sent to logs).
//  2. A device code: approve it on a signed-in device or with `exui approve CODE` on the Mac.
// Works inside installed web apps (Dock / Home Screen), which have their own cookie storage.

import { Copy, Check } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useCopy } from "@/components/code-block";
import { Logo } from "@/components/shell/sidebar";
import { Button, Spinner } from "@/components/ui";
import { api } from "@/lib/api";
import { guessDeviceName } from "@/lib/format";
import type { StartCodeResponse } from "@/lib/types";
import { useClientValue } from "@/lib/client-values";

type Phase = { kind: "checking" } | { kind: "name" } | { kind: "code"; id: string; code: string; expiresAt: number } | { kind: "error"; message: string };

export default function Login() {
  const [phase, setPhase] = useState<Phase>({ kind: "checking" });
  const defaultName = useClientValue(guessDeviceName, "Browser");
  const [typedName, setName] = useState<string | null>(null);
  const name = typedName ?? defaultName;
  const [busy, setBusy] = useState(false);
  const [copied, copy] = useCopy();
  const polling = useRef(false);

  useEffect(() => {
    const token = new URLSearchParams(location.hash.slice(1)).get("t");
    if (token) {
      history.replaceState(null, "", "/login");
      api
        .post("/api/auth/exchange", { token, deviceName: guessDeviceName() })
        .then(() => location.replace("/"))
        .catch((e: Error) => setPhase({ kind: "error", message: e.message }));
      return;
    }
    api
      .get("/api/auth/me")
      .then(() => location.replace("/"))
      .catch(() => setPhase({ kind: "name" }));
  }, []);

  useEffect(() => {
    if (phase.kind !== "code" || polling.current) return;
    polling.current = true;
    let stop = false;
    const tick = async () => {
      while (!stop) {
        await new Promise((r) => setTimeout(r, 2000));
        if (stop) return;
        if (Date.now() > phase.expiresAt) {
          setPhase({ kind: "error", message: "The code expired. Start again." });
          return;
        }
        try {
          const r = await api.get<{ status: string }>(`/api/auth/code/${phase.id}`);
          if (r.status === "approved") {
            location.replace("/");
            return;
          }
        } catch (e) {
          setPhase({ kind: "error", message: (e as Error).message });
          return;
        }
      }
    };
    void tick();
    return () => {
      stop = true;
      polling.current = false;
    };
  }, [phase]);

  const start = async () => {
    setBusy(true);
    try {
      const r = await api.post<StartCodeResponse>("/api/auth/code", { deviceName: name.trim() || "Browser" });
      setPhase({ kind: "code", id: r.id, code: r.code, expiresAt: Date.now() + r.expiresIn * 1000 });
    } catch (e) {
      setPhase({ kind: "error", message: (e as Error).message });
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="flex min-h-dvh items-center justify-center px-5">
      <div className="w-full max-w-sm">
        <div className="mb-8 flex items-center gap-2.5">
          <Logo className="size-7" />
          <span className="text-lg font-semibold tracking-[-0.01em]">ExUI</span>
        </div>
        {phase.kind === "checking" && <Spinner />}
        {phase.kind === "name" && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void start();
            }}
          >
            <h1 className="text-xl font-semibold">Sign in this device</h1>
            <p className="mt-2 text-[13.5px] leading-relaxed text-fg-muted">
              ExUI controls Codex on your Mac, so every device must be approved once.
            </p>
            <label className="mt-6 block text-[13px] font-medium" htmlFor="device-name">
              Device name
            </label>
            <input
              id="device-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              maxLength={80}
              className="mt-1.5 h-10 w-full rounded-control border border-edge bg-surface px-3 text-[14px] outline-none focus:border-accent focus:ring-2 focus:ring-accent-soft"
            />
            <Button type="submit" variant="primary" className="mt-4 h-10 w-full" loading={busy}>
              Get a sign-in code
            </Button>
          </form>
        )}
        {phase.kind === "code" && (
          <div>
            <h1 className="text-xl font-semibold">Approve this device</h1>
            <p className="mt-2 text-[13.5px] leading-relaxed text-fg-muted">On a device that&apos;s already signed in, approve the request showing this code:</p>
            <div className="glass-raised my-6 rounded-pane border border-edge py-6 text-center font-mono text-4xl font-semibold tracking-[0.2em]" aria-live="polite">
              {phase.code}
            </div>
            <p className="text-[13.5px] text-fg-muted">Or run this in Terminal on your Mac:</p>
            <button
              type="button"
              onClick={() => copy(`exui approve ${phase.code}`)}
              className="well mt-2 flex w-full items-center justify-between rounded-control border border-well-edge px-3 py-2.5 font-mono text-[13px] hover:border-edge-strong"
            >
              exui approve {phase.code}
              {copied ? <Check className="size-4 text-ok" /> : <Copy className="size-4 text-fg-faint" />}
            </button>
            <p className="mt-6 flex items-center gap-2 text-[13px] text-fg-faint">
              <Spinner className="size-3.5" /> Waiting for approval…
            </p>
          </div>
        )}
        {phase.kind === "error" && (
          <div>
            <h1 className="text-xl font-semibold">Couldn&apos;t sign in</h1>
            <p className="mt-2 text-[13.5px] text-danger">{phase.message}</p>
            <Button className="mt-6" onClick={() => setPhase({ kind: "name" })}>
              Try again
            </Button>
          </div>
        )}
      </div>
    </main>
  );
}
