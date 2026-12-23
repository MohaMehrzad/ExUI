"use client";

import { windowLabel } from "@/lib/codex";
import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { ArrowUpRight, Bot, CircleAlert, CircleCheck, Plug, Puzzle, ShieldCheck, WandSparkles, Webhook } from "lucide-react";
import Link from "next/link";
import type { ReactNode } from "react";
import { Meter, PageHeader, Skeleton, StatusText } from "@/components/control/kit";
import { useAccount, useAudit, useHooks, usePlugins, useResources, useUsage } from "@/lib/control/queries";
import { timeAgo } from "@/lib/format";
import { useDoctor } from "@/lib/queries";
import { useApp } from "@/lib/store";
import type { McpServer } from "@/lib/types";
import { auditDetail, auditLabel } from "@/features/control/audit";
import { controlHref, type SectionId } from "@/features/control/nav";

function Card({ title, href, children, className }: { title: string; href?: string; children: ReactNode; className?: string }) {
  return (
    <section className={clsx("glass-pane rounded-well border border-edge p-4", className)}>
      <div className="mb-3 flex items-center justify-between gap-2">
        <h2 className="text-[13px] font-semibold">{title}</h2>
        {href && (
          <Link href={href} className="inline-flex items-center gap-0.5 text-[12px] text-fg-muted hover:text-fg" aria-label={`Open ${title}`}>
            Open <ArrowUpRight className="size-3" aria-hidden />
          </Link>
        )}
      </div>
      {children}
    </section>
  );
}

interface Attention {
  tone: "warn" | "danger";
  text: string;
  section: SectionId;
  action: string;
}

function useAttention(): { items: Attention[]; loading: boolean } {
  const qc = useQueryClient();
  const doctor = useDoctor();
  const account = useAccount();
  const usage = useUsage();
  const items: Attention[] = [];
  if (account.data && account.data.loggedIn === false) items.push({ tone: "danger", text: "Codex isn't signed in", section: "account", action: "Sign in" });
  for (const c of doctor.data?.checks ?? []) {
    if (!c.ok && c.id !== "tailscale") items.push({ tone: "warn", text: c.title, section: "advanced", action: "Fix" });
  }
  const highest = usage.windows.sort((a, b) => b.used - a.used)[0];
  if (highest && highest.used >= 80) items.push({ tone: "warn", text: `You've used ${highest.used}% of your ${windowLabel(highest.key, highest.minutes).toLowerCase()}`, section: "usage", action: "View" });
  // MCP status is only known once the MCP page has been opened (it starts every server).
  const mcp = qc.getQueryData<{ servers: McpServer[] }>(["control", "mcp", null]);
  const needsAuth = mcp?.servers.filter((s) => s.status === "needs-auth").length ?? 0;
  const failed = mcp?.servers.filter((s) => s.status === "failed").length ?? 0;
  if (needsAuth) items.push({ tone: "warn", text: `${needsAuth} MCP server${needsAuth > 1 ? "s need" : " needs"} you to sign in`, section: "mcp", action: "Sign in" });
  if (failed) items.push({ tone: "danger", text: `${failed} MCP server${failed > 1 ? "s" : ""} couldn't connect`, section: "mcp", action: "Check" });
  return { items, loading: doctor.isLoading || account.isLoading };
}

function AttentionCard() {
  const { items, loading } = useAttention();
  return (
    <Card title="Needs attention" className="sm:col-span-2">
      {loading ? (
        <Skeleton className="h-5 w-1/2" />
      ) : items.length === 0 ? (
        <p className="flex items-center gap-2 text-[13.5px]">
          <CircleCheck className="size-4 text-ok" aria-hidden /> Everything looks good.
        </p>
      ) : (
        <ul className="space-y-2">
          {items.map((it, i) => (
            <li key={i} className="flex items-center gap-2.5 text-[13.5px]">
              <CircleAlert className={clsx("size-4 shrink-0", it.tone === "danger" ? "text-danger" : "text-warn")} aria-hidden />
              <span className="min-w-0 flex-1">{it.text}</span>
              <Link href={controlHref(it.section)} className="shrink-0 rounded-md px-2 py-0.5 text-[12.5px] font-medium text-accent hover:bg-accent-soft">
                {it.action}
              </Link>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

function UsageCard() {
  const { data, windows, isLoading } = useUsage();
  return (
    <Card title="Usage" href={controlHref("usage")}>
      {isLoading ? (
        <Skeleton className="h-10" />
      ) : !windows.length ? (
        <p className="text-[13px] text-fg-muted">{data?.refreshFailed ? "Couldn’t refresh plan limits." : "Plan limits are unavailable."}</p>
      ) : (
        <div className="space-y-4">
          {windows.map((w) => <Meter key={w.key} label={windowLabel(w.key, w.minutes)} value={w.used} />)}
        </div>
      )}
    </Card>
  );
}

function AccountCard() {
  const { data, isLoading } = useAccount();
  const { data: doctor } = useDoctor();
  const live = useApp((s) => s.live);
  const working = Object.values(live).filter((s) => s.state === "running" || s.state === "awaiting_input").length;
  const str = (v: unknown) => (typeof v === "string" ? v : "");
  return (
    <Card title="Codex" href={controlHref("account")}>
      {isLoading ? (
        <Skeleton className="h-10" />
      ) : (
        <dl className="space-y-1.5 text-[13px]">
          <div className="flex justify-between gap-3">
            <dt className="text-fg-muted">Account</dt>
            <dd className="min-w-0 truncate">{data?.loggedIn ? str(data.email) || "Signed in" : <StatusText tone="warn">Signed out</StatusText>}</dd>
          </div>
          {(str(data?.planTier) || str(data?.subscriptionType)) && (
            <div className="flex justify-between gap-3">
              <dt className="text-fg-muted">Plan</dt>
              <dd>{str(data?.planTier) || str(data?.subscriptionType)}</dd>
            </div>
          )}
          <div className="flex justify-between gap-3">
            <dt className="text-fg-muted">Version</dt>
            <dd>{doctor?.cli.version ?? "—"}</dd>
          </div>
          <div className="flex justify-between gap-3">
            <dt className="text-fg-muted">Working now</dt>
            <dd>{working ? `${working} session${working > 1 ? "s" : ""}` : "Nothing"}</dd>
          </div>
        </dl>
      )}
    </Card>
  );
}

function Tile({ icon, label, value, href, loading }: { icon: ReactNode; label: string; value: ReactNode; href: string; loading?: boolean }) {
  return (
    <Link href={href} className="flex items-center gap-3 rounded-lg px-2.5 py-2 outline-none hover:bg-subtle focus-visible:ring-2 focus-visible:ring-accent">
      <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-subtle text-fg-muted [&>svg]:size-4">{icon}</span>
      <span className="min-w-0 flex-1">
        <span className="block text-[12px] text-fg-muted">{label}</span>
        <span className="block text-[15px] font-semibold tabular-nums">{loading ? <Skeleton className="mt-1 h-4 w-8" /> : value}</span>
      </span>
    </Link>
  );
}

function CapabilitiesCard() {
  const plugins = usePlugins(false);
  const agents = useResources("agent", null);
  const skills = useResources("skill", null);
  const rules = useResources("rule", null);
  const hooks = useHooks(null);
  const qc = useQueryClient();
  const mcp = qc.getQueryData<{ servers: McpServer[] }>(["control", "mcp", null]);
  const enabledPlugins = (plugins.data?.installed ?? []).filter((p) => p.enabled).length;
  return (
    <Card title="Set up" className="sm:col-span-2">
      <div className="grid grid-cols-2 gap-1 sm:grid-cols-3">
        <Tile icon={<Plug />} label="MCP servers" value={mcp ? mcp.servers.length : "—"} href={controlHref("mcp")} />
        <Tile icon={<Puzzle />} label="Plugins on" value={enabledPlugins} href={controlHref("plugins")} loading={plugins.isLoading} />
        <Tile icon={<Bot />} label="Your agents" value={agents.data?.items.filter((i) => !i.readOnly).length ?? 0} href={controlHref("agents")} loading={agents.isLoading} />
        <Tile icon={<WandSparkles />} label="Skills" value={skills.data?.items.length ?? 0} href={controlHref("skills")} loading={skills.isLoading} />
        <Tile icon={<ShieldCheck />} label="Command rule files" value={rules.data?.items.length ?? "—"} href={controlHref("permissions")} loading={rules.isLoading} />
        <Tile icon={<Webhook />} label="Hooks" value={hooks.data?.hooks.length ?? "—"} href={controlHref("hooks")} loading={hooks.isLoading} />
      </div>
    </Card>
  );
}

function RecentCard() {
  const { data } = useAudit(6);
  if (!data?.length) return null;
  return (
    <Card title="Recent changes" href={controlHref("devices")} className="sm:col-span-2">
      <ul className="space-y-1.5">
        {data.map((a, i) => {
          const d = auditDetail(a.action, a.detail);
          return (
            <li key={i} className="flex items-baseline justify-between gap-3 text-[13px]">
              <span className="min-w-0 truncate">
                {d.sessionId ? (
                  <Link href={`/s?id=${d.sessionId}`} className="hover:underline">
                    {auditLabel(a.action)}
                  </Link>
                ) : (
                  auditLabel(a.action)
                )}{" "}
                {d.text && <span className="text-fg-faint">{d.text}</span>}
              </span>
              <span className="shrink-0 text-[12px] text-fg-faint">{[a.device, timeAgo(a.at)].filter(Boolean).join(" · ")}</span>
            </li>
          );
        })}
      </ul>
    </Card>
  );
}

export default function Overview() {
  return (
    <>
      <PageHeader title="Overview" description="Everything Codex can do on this Mac, in one place." />
      <div className="grid gap-4 sm:grid-cols-2">
        <AttentionCard />
        <UsageCard />
        <AccountCard />
        <CapabilitiesCard />
        <RecentCard />
      </div>
    </>
  );
}
