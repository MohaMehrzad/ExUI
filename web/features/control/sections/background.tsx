"use client";

import { useQueryClient } from "@tanstack/react-query";
import { Layers, MoreHorizontal } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Badge, ConfirmDialog, ErrorBox, ListRow, PageHeader, Section, SkeletonRows, StatusText } from "@/components/control/kit";
import { Dialog, EmptyState, IconButton, Menu } from "@/components/ui";
import { api } from "@/lib/api";
import { runAction, useBackground } from "@/lib/control/queries";
import { useCan } from "@/lib/store";
import { basename, timeAgo } from "@/lib/format";

interface BgSession {
  id: string;
  sessionId?: string;
  cwd?: string;
  kind?: string;
  name?: string;
  state?: string;
  status?: string;
  startedAt?: number;
  pid?: number;
}

function statusOf(s: BgSession): { tone: "ok" | "accent" | "neutral" | "danger"; text: string } {
  const v = s.status ?? s.state ?? "";
  if (v === "busy" || v === "running") return { tone: "accent", text: "Working" };
  if (v === "idle") return { tone: "neutral", text: "Idle" };
  if (v === "waiting" || v === "awaiting_input") return { tone: "ok", text: "Waiting for you" };
  if (v === "done" || v === "exited" || v === "stopped") return { tone: "neutral", text: "Finished" };
  if (v === "failed" || v === "error") return { tone: "danger", text: "Failed" };
  return { tone: "neutral", text: v || "Unknown" };
}

export default function Background() {
  const qc = useQueryClient();
  const router = useRouter();
  const canConfigure = useCan("configure");
  const canStop = useCan("stop");
  const { data, isLoading, error, refetch } = useBackground();
  const [logs, setLogs] = useState<{ s: BgSession; text: string | null } | null>(null);
  const [removing, setRemoving] = useState<BgSession | null>(null);
  const sessions = (Array.isArray(data) ? data : []) as BgSession[];
  const background = sessions.filter((s) => s.kind !== "interactive");
  const terminals = sessions.filter((s) => s.kind === "interactive");

  const act = async (s: BgSession, action: "stop" | "remove", done: string) => {
    const url = action === "stop" && s.kind === "live"
      ? `/api/sessions/${encodeURIComponent(s.sessionId ?? s.id)}/stop`
      : `/api/control/background/${encodeURIComponent(s.id)}/${action}`;
    await runAction(`Couldn't ${action} ${s.name ?? s.id}`, () => api.post(url), done);
    await qc.invalidateQueries({ queryKey: ["control", "background"] });
  };

  const row = (s: BgSession, controls: boolean) => {
    const st = statusOf(s);
    return (
      <ListRow
        key={s.id + (s.pid ?? "")}
        title={s.name ?? s.id}
        description={
          <span className="flex flex-wrap items-center gap-x-3">
            <StatusText tone={st.tone}>{st.text}</StatusText>
            {s.cwd && <span title={s.cwd}>{basename(s.cwd)}</span>}
            {s.startedAt && <span>started {timeAgo(s.startedAt)}</span>}
          </span>
        }
        meta={s.kind === "interactive" ? <Badge>terminal</Badge> : null}
        actions={
          <Menu.Root>
            <Menu.Trigger asChild>
              <IconButton label={`More for ${s.name ?? s.id}`} size="sm">
                <MoreHorizontal className="size-4" />
              </IconButton>
            </Menu.Trigger>
            <Menu.Content>
              {s.sessionId && (
                <Menu.Item onSelect={() => router.push(`/s?id=${encodeURIComponent(s.sessionId ?? "")}`)}>Open conversation</Menu.Item>
              )}
              {controls && (
                <>
                  <Menu.Item
                    onSelect={async () => {
                      setLogs({ s, text: null });
                      const r = await api.get<{ text: string }>(`/api/control/background/${encodeURIComponent(s.id)}/logs`).catch((e: Error) => ({ text: e.message }));
                      setLogs({ s, text: r.text });
                    }}
                  >
                    Show output
                  </Menu.Item>
                  {canStop && (s.kind === "live" || canConfigure) && statusOf(s).text !== "Finished" && (
                    <Menu.Item onSelect={() => act(s, "stop", `${s.name ?? s.id} stopped`)}>Stop</Menu.Item>
                  )}
                  {canConfigure && (
                    <>
                      <Menu.Separator />
                      <Menu.Item danger onSelect={() => setRemoving(s)}>
                        Remove…
                      </Menu.Item>
                    </>
                  )}
                </>
              )}
            </Menu.Content>
          </Menu.Root>
        }
      />
    );
  };

  return (
    <>
      <PageHeader
        title="Background"
        description="See active ExUI sessions and Codex conversations open in your terminal."
      />
      {error ? (
        <ErrorBox error={error} retry={() => refetch()} />
      ) : isLoading ? (
        <Section flush>
          <SkeletonRows rows={2} />
        </Section>
      ) : sessions.length === 0 ? (
        <Section flush>
          <EmptyState icon={<Layers />} title="Nothing running in the background">
            Start a session and switch to another conversation. Your work continues on the Mac.
          </EmptyState>
        </Section>
      ) : (
        <>
          {background.length > 0 && (
            <Section title="Background sessions" flush>
              {background.map((s) => row(s, true))}
            </Section>
          )}
          {terminals.length > 0 && (
            <Section title="Open in a terminal" description="Shown here so you know what's running; open them to read along." flush>
              {terminals.map((s) => row(s, false))}
            </Section>
          )}
        </>
      )}
      <p className="px-1 text-[12px] text-fg-faint">
        Sessions started in ExUI live in the <Link href="/" className="underline">sidebar</Link>.
      </p>
      {logs && (
        <Dialog open onOpenChange={(o) => !o && setLogs(null)} title={logs.s.name ?? logs.s.id} description="Latest output" className="max-w-2xl">
          {logs.text === null ? <SkeletonRows rows={4} /> : <pre className="max-h-[min(60dvh,40rem)] overflow-auto whitespace-pre-wrap break-words font-mono text-[12px] leading-relaxed text-fg-muted">{logs.text || "No output yet."}</pre>}
        </Dialog>
      )}
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing?.name ?? removing?.id ?? ""}?`}
        description="It stops if it's still running and disappears from this list. Its conversation stays in your history."
        confirmLabel="Remove"
        danger
        onConfirm={async () => {
          if (removing) await act(removing, "remove", "Removed");
        }}
      />
    </>
  );
}
