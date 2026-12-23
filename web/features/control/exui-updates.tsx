"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Badge, ErrorBox, Row, Section, SkeletonRows, Toggle } from "@/components/control/kit";
import { Button } from "@/components/ui";
import { api } from "@/lib/api";
import { useMe } from "@/lib/queries";
import { errorMessage, toast } from "@/lib/toast";

const route = "/api/control/updates";
const queryKey = ["control", "updates"];
const states = {
  idle: ["Ready to check", "neutral"],
  checking: ["Checking…", "accent"],
  current: ["Up to date", "ok"],
  waiting: ["Waiting to install", "accent"],
  installing: ["Installing…", "accent"],
  updated: ["Updated", "ok"],
  failed: ["Update failed", "danger"],
  rolledBack: ["Previous version restored", "warn"],
  disabled: ["Automatic updates off", "neutral"],
  unavailable: ["Unavailable", "neutral"],
} as const;

type UpdateStatus = {
  enabled: boolean;
  currentVersion: string;
  availableVersion: string | null;
  checkedAt: number | null;
  channel: "local" | "https";
  status: keyof typeof states;
  detail: string | null;
};
type UpdateAction = { action: "check" } | { action: "configure"; enabled: boolean };

export function ExuiUpdates() {
  const { data: me } = useMe();
  const qc = useQueryClient();
  const { data, error, refetch } = useQuery({
    queryKey,
    queryFn: () => api.get<UpdateStatus>(route),
    enabled: me?.remote === false,
    refetchInterval: ({ state }) => {
      const status = state.data?.status;
      if (status === "unavailable") return false;
      return status === "checking" || status === "waiting" || status === "installing" ? 2_000 : 15_000;
    },
    retry: false,
  });
  const change = useMutation({
    mutationFn: (action: UpdateAction) => api.post<UpdateStatus>(route, action),
    onSuccess: async (next) => {
      // An earlier poll must not overwrite the server's response to the click.
      await qc.cancelQueries({ queryKey });
      qc.setQueryData(queryKey, next);
    },
    onError: (e, request) => {
      toast.error(request.action === "check" ? "Couldn’t check for updates" : "Couldn’t change automatic updates", errorMessage(e));
      void refetch();
    },
  });

  if (me?.remote) {
    return <Section title="ExUI updates"><Row title="Open ExUI on your Mac to manage updates." /></Section>;
  }
  if (!me || !data) {
    return (
      <Section title="ExUI updates">
        {error ? <ErrorBox title="Couldn’t load ExUI updates" error={error} retry={() => refetch()} /> : <SkeletonRows rows={2} />}
      </Section>
    );
  }

  const checking = data.status === "checking" || (change.isPending && change.variables.action === "check");
  const locked = change.isPending || data.status === "installing" || data.status === "unavailable" || !!error;
  const [label, tone] = states[checking ? "checking" : data.status];
  const statusText = !checking && !data.enabled && data.status === "waiting" ? "Update available" : label;
  const available = data.availableVersion && data.status !== "failed" && data.status !== "rolledBack";
  return (
    <Section title="ExUI updates">
      <Row
        title={`Version ${data.currentVersion}`}
        source={<span role="status"><Badge tone={error ? "warn" : tone}>{error ? "Status unavailable" : statusText}</Badge></span>}
        description={
          <div className="space-y-1 [overflow-wrap:anywhere]">
            <p>
              {data.channel === "local" ? "Local releases on this Mac" : "Online releases via HTTPS"}
              {data.checkedAt != null && ` · Last checked ${new Date(data.checkedAt).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}`}
            </p>
            {available && !checking && !error && (
              <p className="text-fg">Version {data.availableVersion} available.{!data.enabled && " Turn on automatic updates to install it."}</p>
            )}
            {data.detail && !checking && !error && <p>{data.detail}</p>}
          </div>
        }
      >
        <Button size="sm" className="max-sm:min-h-11" loading={checking} disabled={locked} onClick={() => change.mutate({ action: "check" })}>
          Check for updates
        </Button>
      </Row>
      <Row
        title="Automatic updates"
        htmlFor="exui-auto-updates"
        description="Check at startup and every hour. Install signed updates when chats and jobs are idle and all terminals are closed."
      >
        <Toggle
          id="exui-auto-updates"
          label="Automatic ExUI updates"
          checked={data.enabled}
          disabled={locked || checking}
          onChange={(enabled) => change.mutate({ action: "configure", enabled })}
        />
      </Row>
      {error && <ErrorBox title="Couldn’t refresh ExUI updates" error={error} retry={() => refetch()} />}
    </Section>
  );
}
