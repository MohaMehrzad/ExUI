"use client";

import { useQueryClient } from "@tanstack/react-query";
import { ArrowUpRight, RefreshCw } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button } from "@/components/ui";
import { controlHref } from "@/features/control/nav";
import { api } from "@/lib/api";
import { useDoctor } from "@/lib/queries";
import { errorMessage } from "@/lib/toast";

const guides = [
  ["Codex", "https://developers.openai.com/codex/cli/"],
  ["Antigravity", "https://antigravity.google/docs/getting-started/?app=antigravity&tab=cli"],
];

export function InstallGuides() {
  return (
    <div className="flex flex-wrap justify-center gap-2">
      {guides.map(([name, href]) => (
        <a key={name} href={href} rel="noopener noreferrer" target="_blank"
          className="action glass-raised inline-flex items-center gap-1.5 border border-edge text-sm font-semibold hover:bg-hover"
          data-variant="secondary">
          {name} guide <ArrowUpRight className="size-4 shrink-0 text-fg-muted" aria-hidden />
          <span className="sr-only"> (opens in a new tab)</span>
        </a>
      ))}
    </div>
  );
}

export function ToolSetup() {
  const { refetch } = useDoctor();
  const client = useQueryClient();
  const [checking, setChecking] = useState(false);
  const [message, setMessage] = useState("");

  async function checkTools() {
    if (checking) return;
    setChecking(true);
    setMessage("");
    try {
      // The install may have changed the Mac's PATH since ExUI started.
      await api.post("/api/system/reload-env");
      await client.cancelQueries({ queryKey: ["doctor"] });
      const result = await refetch();
      if (result.error) throw result.error;
      if (result.isPaused || !result.data) {
        setMessage("Reconnect to your Mac and try again.");
      } else if (result.data.checks.some((c) => c.id === "cli" && !c.ok)) {
        setMessage("ExUI still can’t find either tool on your Mac. Check the installation or open diagnostics.");
      } else {
        void client.invalidateQueries({ queryKey: ["control"] });
        void client.invalidateQueries({ queryKey: ["agent-team"] });
      }
    } catch (err) {
      setMessage("Couldn’t check your Mac. " + errorMessage(err));
    } finally {
      setChecking(false);
    }
  }

  return (
    <>
      <h1>Connect an AI tool</h1>
      <p className="start-guide mx-auto max-w-md">Install one of these command-line tools on your Mac. Follow its guide, then return here to check the connection.</p>
      <div className="mt-5">
        <InstallGuides />
      </div>
      <div className="mt-4 flex flex-wrap items-center justify-center gap-x-4 gap-y-1">
        <Button variant="primary" onClick={checkTools} loading={checking}>
          {!checking && <RefreshCw className="size-4" aria-hidden />} Check connection
        </Button>
        <Link className="inline-flex min-h-11 items-center text-sm font-medium text-accent hover:underline" href={controlHref("advanced")}>Open diagnostics</Link>
      </div>
      <p role="status" className="mx-auto mt-2 max-w-md text-sm text-fg-muted wrap-anywhere">{message}</p>
    </>
  );
}
