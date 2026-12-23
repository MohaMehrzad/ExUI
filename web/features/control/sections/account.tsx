"use client";

import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { ConfirmDialog, ErrorBox, PageHeader, Row, Section, SkeletonRows, StatusText } from "@/components/control/kit";
import { Button, Dialog } from "@/components/ui";
import { TerminalView } from "@/features/terminal/terminal-panel";
import { api } from "@/lib/api";
import { runAction, useAccount } from "@/lib/control/queries";
import type { PtyInfo } from "@/lib/types";

const str = (v: unknown) => (typeof v === "string" && v ? v : null);

const METHOD: Record<string, string> = {
  chatgpt: "ChatGPT",
  api_key: "API key",
  apiKey: "API key",
};

export default function Account() {
  const qc = useQueryClient();
  const { data, isLoading, error, refetch } = useAccount();
  const [term, setTerm] = useState<PtyInfo | null>(null);
  const [signingOut, setSigningOut] = useState(false);
  const loggedIn = data?.loggedIn === true;

  const signIn = async () => {
    const info = await runAction("Couldn't start sign-in", () => api.post<PtyInfo>("/api/terminals", { kind: "login", cols: 100, rows: 28 }));
    if (info) setTerm(info);
  };

  return (
    <>
      <PageHeader title="Account" description="The account Codex uses on this Mac. ExUI uses the same sign-in." />
      {error ? (
        <ErrorBox error={error} retry={() => refetch()} />
      ) : isLoading ? (
        <SkeletonRows rows={3} />
      ) : (
        <Section>
          <Row title="Status" description={loggedIn ? null : "Sign in to use Codex."}>
            <StatusText tone={loggedIn ? "ok" : "warn"}>{loggedIn ? "Signed in" : "Signed out"}</StatusText>
          </Row>
          {loggedIn && (
            <>
              {str(data?.email) && <Row title="Email" description={str(data?.email)} />}
              {str(data?.orgName) && <Row title="Organization" description={str(data?.orgName)} />}
              {(str(data?.subscriptionType) || str(data?.planTier)) && <Row title="Plan" description={str(data?.planTier) ?? str(data?.subscriptionType)} />}
              <Row title="Signed in with" description={METHOD[str(data?.authMethod) ?? ""] ?? str(data?.authMethod) ?? "—"} />
              {str(data?.apiProvider) && str(data?.apiProvider) !== "firstParty" && <Row title="Provider" description={str(data?.apiProvider)} />}
            </>
          )}
          <Row title={loggedIn ? "Switch account" : "Sign in"} description="Opens Codex's sign-in on this Mac. Follow the link it shows, then come back.">
            <Button variant={loggedIn ? "secondary" : "primary"} onClick={signIn}>
              {loggedIn ? "Sign in again…" : "Sign in…"}
            </Button>
            {loggedIn && (
              <Button variant="ghost" className="text-danger" onClick={() => setSigningOut(true)}>
                Sign out
              </Button>
            )}
          </Row>
        </Section>
      )}
      <Dialog
        open={!!term}
        onOpenChange={(o) => {
          if (!o && term) {
            api.del(`/api/terminals/${term.id}`).catch(() => {});
            setTerm(null);
            void qc.invalidateQueries({ queryKey: ["control"] });
          }
        }}
        title="Sign in to Codex"
        size="fill"
        className="max-w-3xl"
      >
        {term && (
          <div className="min-h-0 flex-1 overflow-hidden rounded-well border border-well-edge">
            <TerminalView ptyId={term.id} onExit={() => void qc.invalidateQueries({ queryKey: ["control"] })} />
          </div>
        )}
      </Dialog>
      <ConfirmDialog
        open={signingOut}
        onOpenChange={setSigningOut}
        title="Sign out of Codex?"
        description="Sessions on this Mac — in ExUI and in your terminal — stop working until you sign in again."
        confirmLabel="Sign out"
        danger
        onConfirm={async () => {
          await runAction("Couldn't sign out", () => api.post("/api/control/account/logout"), "Signed out");
          await qc.invalidateQueries({ queryKey: ["control"] });
        }}
      />
    </>
  );
}
