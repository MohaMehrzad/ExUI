"use client";

// A link from the Mac carries a single-use token in the fragment.
// A browser without that link can ask an existing device for approval.
import { ArrowRight, Check, Copy, KeyRound, ShieldCheck } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useCopy } from "@/components/code-block";
import { AccessPanel } from "@/components/access-panel";
import { Button, Spinner } from "@/components/ui";
import { ApiError, api } from "@/lib/api";
import { useClientValue } from "@/lib/client-values";
import { guessDeviceName } from "@/lib/format";
import { errorMessage } from "@/lib/toast";
import type { StartCodeResponse } from "@/lib/types";

type Phase =
  | { kind: "checking" }
  | { kind: "name" }
  | { kind: "code"; id: string; code: string; expiresAt: number }
  | { kind: "error"; message: string; checkSession?: boolean };

export default function Login() {
  const [phase, setPhase] = useState<Phase>({ kind: "checking" });
  const defaultName = useClientValue(guessDeviceName, "Browser");
  const [typedName, setName] = useState<string | null>(null);
  const name = typedName ?? defaultName;
  const invalidName = !name.trim() || new TextEncoder().encode(name.trim()).length > 80;
  const [busy, setBusy] = useState(false);
  const [copied, copy, copyError] = useCopy();
  const revision = useRef(0);
  const [checks, setChecks] = useState(0);
  const [pollOffline, setPollOffline] = useState(false);

  useEffect(() => {
    let active = true;
    const checkLogin = async (checkSession = false) => {
      if (!active) return;
      const token = new URLSearchParams(location.hash.slice(1)).get("t");
      if (!token && !checkSession) return;
      const ticket = ++revision.current;
      if (token) {
        history.replaceState(history.state, "", "/login");
        setPhase({ kind: "checking" });
        setBusy(false);
      }
      try {
        if (token) await api.post("/api/auth/exchange", { token, deviceName: guessDeviceName() });
        else await api.get("/api/auth/me");
        if (active && revision.current === ticket) location.replace("/");
      } catch (error) {
        if (!active || revision.current !== ticket) return;
        if (!token && error instanceof ApiError && error.status === 401) setPhase({ kind: "name" });
        else setPhase({ kind: "error", message: errorMessage(error), checkSession: !token || !(error instanceof ApiError) || !error.status || error.status >= 500 });
      }
    };
    // A link can open in an existing /login tab without remounting this page.
    // Begin after effect setup so Strict Mode's discarded mount cannot redeem the link.
    const onLink = () => void checkLogin();
    queueMicrotask(() => void checkLogin(true));
    window.addEventListener("hashchange", onLink);
    return () => {
      active = false;
      window.removeEventListener("hashchange", onLink);
    };
  }, [checks]);

  useEffect(() => {
    if (phase.kind !== "code") return;
    const ticket = revision.current;
    const controller = new AbortController();
    const current = () => !controller.signal.aborted && revision.current === ticket;
    const tick = async () => {
      if (!current()) return;
      if (Date.now() >= phase.expiresAt) {
        setPhase({ kind: "error", message: "This code expired. Request a new code to try again." });
        return;
      }
      try {
        const result = await api.get<{ status: string }>(`/api/auth/code/${phase.id}`, controller.signal);
        if (!current()) return;
        setPollOffline(false);
        if (result.status === "approved") location.replace("/");
        else timer = window.setTimeout(tick, 2000);
      } catch (error) {
        if (!current()) return;
        if (error instanceof ApiError && (!error.status || error.status >= 500)) {
          // The code is still valid. Keep it visible rather than generating another request.
          setPollOffline(true);
          timer = window.setTimeout(tick, 3000);
        } else {
          setPhase({ kind: "error", message: errorMessage(error) });
        }
      }
    };
    let timer = window.setTimeout(tick, 2000);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [phase]);

  const start = async () => {
    if (busy || invalidName) return;
    const ticket = ++revision.current;
    setBusy(true);
    setPollOffline(false);
    try {
      const r = await api.post<StartCodeResponse>("/api/auth/code", { deviceName: name.trim() });
      if (revision.current === ticket) setPhase({ kind: "code", id: r.id, code: r.code, expiresAt: Date.now() + r.expiresIn * 1000 });
    } catch (error) {
      if (revision.current === ticket) setPhase({ kind: "error", message: errorMessage(error) });
    } finally {
      if (revision.current === ticket) setBusy(false);
    }
  };

  return (
    <AccessPanel
      footer={phase.kind === "name" && (
        <p className="mx-auto mt-5 flex max-w-sm items-start gap-2 px-2 text-[.82rem] leading-relaxed text-fg-muted">
          <ShieldCheck className="mt-0.5 size-4 shrink-0" aria-hidden />
          <span>First time here? Open the ExUI app on your Mac to sign in there. You can then approve other devices.</span>
        </p>
      )}
    >
      {phase.kind === "checking" && (
        <p role="status" className="flex justify-center gap-2 text-sm text-fg-muted"><Spinner /> Checking sign-in…</p>
      )}
      {phase.kind === "name" && (
        <form onSubmit={(e) => { e.preventDefault(); void start(); }}>
          <h1 className="text-[1.75rem] font-semibold tracking-[-.045em]">Connect to your Mac</h1>
          <p className="mt-2 text-sm leading-relaxed text-fg-muted">
            Give this device a name you’ll recognize. You’ll get a code to approve in ExUI on a device where you’re already signed in.
          </p>
          <label className="mt-6 block text-[.83rem] font-semibold" htmlFor="device-name">Device name</label>
          <input
            id="device-name"
            value={name}
            disabled={busy}
            onChange={(e) => setName(e.target.value)}
            maxLength={80}
            aria-invalid={invalidName}
            aria-describedby={invalidName ? "device-error" : undefined}
            className="mt-2 h-12 w-full rounded-control border border-edge-strong bg-surface px-3.5 text-base outline-none focus:border-accent focus:ring-2 focus:ring-accent-soft"
          />
          {invalidName && <p id="device-error" role="alert" className="mt-1.5 text-[.81rem] text-danger">
            {name.trim() ? "Choose a shorter name. Some characters take more space." : "Enter a name for this device."}
          </p>}
          <Button type="submit" variant="primary" className="mt-4 min-h-12 w-full" disabled={invalidName} loading={busy}>
            Get a sign-in code <ArrowRight className="size-4" aria-hidden />
          </Button>
        </form>
      )}
      {phase.kind === "code" && (
        <div>
          <h1 className="text-[1.6rem] font-semibold">Approve this device</h1>
          <p className="mt-2 text-sm leading-relaxed text-fg-muted">
            Find the request for <strong className="wrap-anywhere text-fg">{name.trim()}</strong> in ExUI on a signed-in device. Approve it only if the codes match.
          </p>
          <div className="well my-5 rounded-well border border-edge p-4 text-center">
            <p aria-label="Sign-in code" className="font-mono text-[clamp(1.4rem,8vw,2.15rem)] font-semibold tracking-[.1em] select-all" aria-live="polite">{phase.code}</p>
            <p className="mt-1 text-xs text-fg-muted">Expires at {new Date(phase.expiresAt).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit", second: "2-digit" })}</p>
          </div>
          <p className="text-[.82rem] text-fg-muted">You can also run this in Terminal on your Mac.</p>
          <button type="button" onClick={() => copy(`exui approve ${phase.code}`)}
            aria-label={copied ? "Command copied" : "Copy approval command"}
            className="mt-2 flex min-h-11 w-full items-center justify-between gap-2 rounded-control border border-edge px-3 py-2.5 text-left text-[.81rem] hover:bg-hover">
            <code className="select-all wrap-anywhere">exui approve {phase.code}</code>
            {copied ? <Check className="size-4 shrink-0 text-ok" /> : <Copy className="size-4 shrink-0 text-fg-faint" />}
          </button>
          {copyError && <p role="alert" className="mt-2 text-xs text-danger">{copyError}</p>}
          <p className="mt-6 flex items-center gap-2 text-[.81rem] text-fg-muted" role="status">
            <Spinner className="size-3.5" /> {pollOffline ? "Reconnecting to your Mac…" : "Waiting for approval…"}
          </p>
        </div>
      )}
      {phase.kind === "error" && (
        <div>
          <h1 className="text-[1.6rem] font-semibold">Couldn’t sign in</h1>
          <p className="mt-2 text-sm wrap-anywhere text-danger" role="alert">{phase.message}</p>
          <Button variant="primary" className="mt-6" onClick={() => {
            if (!phase.checkSession) return setPhase({ kind: "name" });
            setPhase({ kind: "checking" });
            setChecks((value) => value + 1);
          }}>
            <KeyRound className="size-4" aria-hidden /> Try again
          </Button>
        </div>
      )}
    </AccessPanel>
  );
}
