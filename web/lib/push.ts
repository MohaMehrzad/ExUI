// Web Push on this device: notifications from the Mac even while ExUI is closed. The server
// side is crates/cui-server/src/push.rs; the service worker (public/sw.js) shows them.

import { api } from "@/lib/api";
import { readStorage, writeStorage } from "@/lib/client-values";
import type { PushInfo } from "@/lib/types";

/** "1" while this device has a push subscription (in-page notifications then step aside). */
export const PUSH_KEY = "exui-push";

export type PushSupport = "ok" | "unsupported" | "needs-install";

/** Can this browser receive push? iPhone and iPad only from the Home Screen app. */
export function pushSupport(): PushSupport {
  if (typeof window === "undefined") return "unsupported";
  const ios = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const standalone = matchMedia("(display-mode: standalone)").matches;
  if (window.isSecureContext && "serviceWorker" in navigator && "PushManager" in window && typeof Notification !== "undefined") return "ok";
  return ios && !standalone ? "needs-install" : "unsupported";
}

function keyBytes(base64url: string): Uint8Array<ArrayBuffer> {
  const b64 = base64url.replace(/-/g, "+").replace(/_/g, "/").padEnd(Math.ceil(base64url.length / 4) * 4, "=");
  const raw = atob(b64);
  const out = new Uint8Array(new ArrayBuffer(raw.length));
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

let revision = 0;

async function subscription() {
  const reg = await navigator.serviceWorker?.getRegistration();
  return (await reg?.pushManager?.getSubscription()) ?? null;
}

async function endpointHash(endpoint: string) {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(endpoint));
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** The browser and the signed-in device must agree before suppressing in-page alerts. */
export async function pushState() {
  const started = revision;
  const prior = readStorage(PUSH_KEY);
  const current = () => revision === started && prior === readStorage(PUSH_KEY);
  try {
    // A passive lookup can stall WebKit on startup before the user allows
    // notifications. Still check the Mac for an old subscription to clean up.
    const allowed = typeof Notification !== "undefined" && Notification.permission === "granted";
    const [info, sub] = await Promise.all([api.get<PushInfo>("/api/push"), allowed ? subscription() : null]);
    const subscribed = !!(info.subscribed && sub && info.endpointHash === await endpointHash(sub.endpoint));
    if (current()) writeStorage(PUSH_KEY, subscribed ? "1" : "0");
    return { subscribed, needsCleanup: !subscribed && (info.subscribed || !!sub) };
  } catch (error) {
    if (current()) writeStorage(PUSH_KEY, "0");
    throw error;
  }
}

export async function clearBrowserPush() {
  const sub = await subscription();
  if (sub && !(await sub.unsubscribe()) && (await subscription())) {
    throw new Error("The browser couldn't remove this subscription. Try again.");
  }
  revision++;
  writeStorage(PUSH_KEY, "0");
}

/** Turns push on for this device. Must run from a click or tap (browsers require it). */
export async function enablePush(): Promise<void> {
  revision++;
  const permission = await Notification.requestPermission();
  if (permission !== "granted") throw new Error("Notifications are blocked for ExUI. Allow them in your browser or system settings, then try again.");
  const reg = await navigator.serviceWorker.ready;
  const { publicKey } = await api.get<PushInfo>("/api/push");
  const subscribe = () => reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(publicKey) });
  let sub: PushSubscription;
  try {
    sub = await subscribe();
  } catch {
    // Subscribed before with another server key (ExUI's data was reset): start over.
    await clearBrowserPush();
    sub = await subscribe();
  }
  await api.post("/api/push/subscription", sub.toJSON());
  revision++;
  writeStorage(PUSH_KEY, "1");
}

/** Turns push off for this device (here and on the server). */
export async function disablePush(): Promise<void> {
  revision++;
  // Either successful removal prevents delivery. Try both even if one fails.
  const [local, server] = await Promise.allSettled([
    clearBrowserPush(),
    api.del("/api/push/subscription").then(() => {
      revision++;
      writeStorage(PUSH_KEY, "0");
    }),
  ]);
  if (server.status === "rejected") throw server.reason;
  if (local.status === "rejected") throw local.reason;
}

export const sendTestPush = () => api.post("/api/push/test");
