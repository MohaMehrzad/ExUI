// Web Push on this device: notifications from the Mac even while ExUI is closed. The server
// side is crates/cui-server/src/push.rs; the service worker (public/sw.js) shows them.

import { api } from "@/lib/api";
import { writeStorage } from "@/lib/client-values";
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

/** Turns push on for this device. Must run from a click or tap (browsers require it). */
export async function enablePush(): Promise<void> {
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
    await (await reg.pushManager.getSubscription())?.unsubscribe();
    sub = await subscribe();
  }
  await api.post("/api/push/subscription", sub.toJSON());
  writeStorage(PUSH_KEY, "1");
}

/** Turns push off for this device (here and on the server). */
export async function disablePush(): Promise<void> {
  const reg = await navigator.serviceWorker.getRegistration();
  await (await reg?.pushManager.getSubscription())?.unsubscribe();
  await api.del("/api/push/subscription");
  writeStorage(PUSH_KEY, "0");
}

export const sendTestPush = () => api.post("/api/push/test");
