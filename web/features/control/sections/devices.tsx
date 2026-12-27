"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Laptop, ShieldCheck, Smartphone } from "lucide-react";
import { useState } from "react";
import { Badge, ConfirmDialog, ListRow, Notice, PageHeader, Row, Section, Segmented, SkeletonRows } from "@/components/control/kit";
import Link from "next/link";
import { Button } from "@/components/ui";
import { api } from "@/lib/api";
import { runAction, useAudit, usePolicy } from "@/lib/control/queries";
import { timeAgo } from "@/lib/format";
import { clearBrowserPush } from "@/lib/push";
import { useMe } from "@/lib/queries";
import { useCan } from "@/lib/store";
import type { Capability, Device, PendingCodeInfo } from "@/lib/types";
import { auditDetail, auditLabel } from "@/features/control/audit";

/** Plain words for each capability; a new one fails to compile until it has words here. */
const CAPABILITY_TEXT: Record<Capability, string> = {
  read: "look at everything",
  stop: "stop Codex and decline its requests",
  chat: "chat and start sessions",
  approve: "approve Codex's requests",
  session_mode: "make sessions less careful",
  trust_folder: "trust folders",
  discard: "delete sessions or undo Codex's changes",
  configure: "change settings, servers, plugins or files",
  terminal: "open a terminal",
  devices: "add or remove devices",
};

/** "They can …, but can't …" from the server's View-only rule. */
function viewOnlyText(allows: Capability[]): string {
  const all = Object.keys(CAPABILITY_TEXT) as Capability[];
  const yes = all.filter((c) => allows.includes(c)).map((c) => CAPABILITY_TEXT[c]);
  const no = all.filter((c) => !allows.includes(c)).map((c) => CAPABILITY_TEXT[c]);
  const and = new Intl.ListFormat("en", { type: "conjunction" });
  const or = new Intl.ListFormat("en", { type: "disjunction" });
  return no.length ? `They can ${and.format(yes)}, but can't ${or.format(no)}.` : `They can ${and.format(yes)}.`;
}

function RemotePolicy({ isRemote }: { isRemote: boolean }) {
  const qc = useQueryClient();
  const { data } = usePolicy();
  const [confirmFull, setConfirmFull] = useState(false);
  const set = async (policy: "full" | "view") => {
    await runAction("Couldn't change remote access", () => api.put("/api/control/remote-policy", { policy }), policy === "view" ? "Other devices can now only look" : "Other devices can now make changes");
    await qc.invalidateQueries({ queryKey: ["control", "policy"] });
  };
  return (
    <Section title="What other devices may do" description="Applies to approved devices that reach this Mac remotely, like your phone over Tailscale.">
      <Row
        title="Remote access"
        description={
          data?.policy === "view"
            ? viewOnlyText(data.viewOnlyAllows)
            : "They can change anything this Mac can — including settings that run commands — except a few things only the Mac itself may do. Every change is recorded below."
        }
      >
        <Segmented
          label="Remote access"
          value={data?.policy ?? null}
          disabled={isRemote}
          onChange={(p) => (p === "full" ? setConfirmFull(true) : set(p))}
          options={[
            { value: "full", label: "Full control" },
            { value: "view", label: "View only" },
          ]}
        />
      </Row>
      {isRemote && <p className="pb-3 text-[12px] text-fg-faint">For safety this can only be changed on the Mac itself.</p>}
      <ConfirmDialog
        open={confirmFull}
        onOpenChange={setConfirmFull}
        title="Allow full control from other devices?"
        description="Approved devices will be able to change anything, including hooks, MCP servers and plugins that run commands on this Mac."
        confirmLabel="Allow full control"
        onConfirm={() => set("full")}
      />
    </Section>
  );
}

function Activity() {
  const { data, isLoading } = useAudit(20);
  return (
    <Section title="Recent changes" description="Everything changed through ExUI, and from which device." flush>
      {isLoading ? (
        <SkeletonRows rows={3} />
      ) : !data?.length ? (
        <p className="px-4 py-4 text-[13px] text-fg-muted">No changes yet.</p>
      ) : (
        data.map((a, i) => {
          const d = auditDetail(a.action, a.detail);
          return (
            <ListRow
              key={i}
              title={d.sessionId ? <Link href={`/s?id=${d.sessionId}`} className="hover:underline">{auditLabel(a.action)}</Link> : auditLabel(a.action)}
              description={d.text ? <span className="break-all font-mono text-[11.5px]">{d.text}</span> : null}
              meta={
                <span className="text-[12px] text-fg-faint">
                  {a.device ?? "unknown device"} · {timeAgo(a.at)}
                </span>
              }
            />
          );
        })
      )}
    </Section>
  );
}

export default function Devices() {
  const qc = useQueryClient();
  const { data: me } = useMe();
  const { data: devices, isLoading } = useQuery({ queryKey: ["devices"], queryFn: () => api.get<Device[]>("/api/devices") });
  const canManage = useCan("devices");
  const { data: codes } = useQuery({ enabled: canManage, queryKey: ["auth-codes"], queryFn: () => api.get<PendingCodeInfo[]>("/api/auth/codes"), refetchInterval: 4000 });
  const [revoking, setRevoking] = useState<Device | null>(null);
  // The server's view: reached remotely now, or signed in remotely.
  const remote = me?.remote ?? true;
  return (
    <>
      <PageHeader title="Devices" description="Phones and computers that can open ExUI." />
      {canManage && (
        <Section title="Add a device">
          <Row
            title="Open ExUI on the new device"
            description={
              <>
                On your phone, use your Mac&apos;s Tailscale address. It shows a code — approve it here, or run <code className="rounded bg-subtle px-1 font-mono text-[12px]">exui approve CODE</code> on this Mac.
              </>
            }
          />
          {(codes ?? []).map((c) => (
            <Row key={c.code} title={`${c.deviceName} is waiting`} description={<>Code <span className="font-mono font-semibold text-fg">{c.code}</span> · {c.remote ? "another device" : "this Mac"}</>}>
              <Button
                variant="primary"
                onClick={async () => {
                  await runAction("Couldn't approve", () => api.post("/api/auth/approve", { code: c.code }), `${c.deviceName} approved`);
                  void qc.invalidateQueries({ queryKey: ["auth-codes"] });
                  void qc.invalidateQueries({ queryKey: ["devices"] });
                }}
              >
                Approve
              </Button>
            </Row>
          ))}
        </Section>
      )}
      <Section title="Signed-in devices" flush>
        {isLoading ? (
          <SkeletonRows rows={2} />
        ) : (
          (devices ?? []).map((d) => {
            const isCurrent = d.id === me?.device.id;
            const Icon = /iPhone|Android|iPad/i.test(d.name) ? Smartphone : Laptop;
            return (
              <ListRow
                key={d.id}
                leading={<Icon className="size-4 text-fg-faint" aria-hidden />}
                title={d.name}
                description={isCurrent ? "This device" : `Active ${timeAgo(d.lastSeenAt)}`}
                meta={d.remote ? <Badge>remote</Badge> : null}
                actions={
                  isCurrent || canManage ? (
                    <Button variant="ghost" size="sm" onClick={() => setRevoking(d)}>
                      {isCurrent ? "Sign out" : "Remove"}
                    </Button>
                  ) : null
                }
              />
            );
          })
        )}
      </Section>
      <RemotePolicy isRemote={remote} />
      {remote && (
        <Notice icon={<ShieldCheck />}>You&apos;re using ExUI remotely. Changes you make are recorded with this device&apos;s name.</Notice>
      )}
      <Activity />
      <ConfirmDialog
        open={!!revoking}
        onOpenChange={(o) => !o && setRevoking(null)}
        title={revoking?.id === me?.device.id ? "Sign out of this device?" : `Remove ${revoking?.name ?? ""}?`}
        description={revoking?.id === me?.device.id ? "You'll need a new code or link from your Mac to sign in again." : "It's signed out right away and needs to be approved again to come back."}
        confirmLabel={revoking?.id === me?.device.id ? "Sign out" : "Remove"}
        danger
        onConfirm={async () => {
          if (!revoking) return;
          if (revoking.id === me?.device.id) {
            await api.post("/api/auth/logout");
            // Revocation already removed this device server-side. Clear any older
            // browser subscription as well without stranding sign-out on a stalled worker.
            await Promise.race([clearBrowserPush().catch(() => {}), new Promise((resolve) => setTimeout(resolve, 1500))]);
            // Full reload on purpose: drops every cached query of the signed-out device.
            // eslint-disable-next-line @next/next/no-location-assign-relative-destination
            location.assign("/login");
            return;
          }
          await runAction("Couldn't remove the device", () => api.del(`/api/devices/${revoking.id}`), `${revoking.name} removed`);
          void qc.invalidateQueries({ queryKey: ["devices"] });
        }}
      />
    </>
  );
}
