"use client";

import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { useShortcut } from "@/components/shell/shortcuts";
import { Menu } from "@/components/ui";
import { basename } from "@/lib/format";
import { nextWaiting, useWaiting, useWaitingTitle } from "@/lib/waiting";

/**
 * "Needs you" in the top bar whenever another session waits for an answer: one click (or W) takes
 * you there. Several waiting: a menu of them. The session on screen doesn't count; its card is
 * already in front of you.
 */
export function WaitingChip() {
  const waiting = useWaiting();
  const titleOf = useWaitingTitle();
  const pathname = usePathname();
  const params = useSearchParams();
  const router = useRouter();
  const current = pathname === "/s" ? params.get("id") : null;
  const others = waiting.filter((w) => w.sessionId !== current);

  useShortcut("waiting.next", () => {
    const next = nextWaiting(waiting, current);
    if (next) router.push(`/s?id=${next.sessionId}`);
  });

  if (!others.length) return null;
  const label = others.length === 1 ? "Needs you" : `${others.length} need you`;
  const chip =
    "ml-1 flex h-7 shrink-0 items-center gap-1.5 rounded-full bg-warn-soft px-2.5 text-[12px] font-medium text-warn transition-colors hover:bg-warn/20 pointer-coarse:h-9";
  const dot = <span className="size-1.5 rounded-full bg-warn" aria-hidden />;

  if (others.length === 1) {
    const w = others[0]!;
    return (
      <button type="button" className={chip} onClick={() => router.push(`/s?id=${w.sessionId}`)} aria-label={`Waiting for you: ${titleOf(w)}`}>
        {dot}
        <span className="max-sm:hidden">{label}</span>
        <span className="sm:hidden">1</span>
      </button>
    );
  }
  return (
    <Menu.Root>
      <Menu.Trigger asChild>
        <button type="button" className={chip} aria-label={`${others.length} sessions are waiting for you`}>
          {dot}
          <span className="max-sm:hidden">{label}</span>
          <span className="sm:hidden">{others.length}</span>
        </button>
      </Menu.Trigger>
      <Menu.Content className="max-w-[320px]">
        {others.map((w) => (
          <Menu.Item key={w.sessionId} onSelect={() => router.push(`/s?id=${w.sessionId}`)} hint={basename(w.cwd)}>
            <span className="block truncate">{titleOf(w)}</span>
          </Menu.Item>
        ))}
      </Menu.Content>
    </Menu.Root>
  );
}
