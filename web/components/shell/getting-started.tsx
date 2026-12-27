"use client";

import { Eye, FolderOpen, Keyboard, LayoutGrid, MessageSquare, ShieldCheck } from "lucide-react";
import { useShortcutSheet } from "@/components/shell/shortcuts";
import { Button, Dialog } from "@/components/ui";
import { useCan } from "@/lib/store";

const steps = [
  { Icon: FolderOpen, title: "Choose a folder", text: "Open a new session and pick the folder on your Mac that holds your project. Only trust folders you know." },
  { Icon: MessageSquare, title: "Ask in your own words", text: "Try “What does this project do?” You can edit an example, add a screenshot or type @ to mention a file before you send." },
  { Icon: ShieldCheck, title: "Choose what’s allowed", text: "Workspace lets your assistant edit project files. Choose Read-only to explore without edits. Review any action that asks for permission." },
];

const viewerSteps = [
  { Icon: LayoutGrid, title: "Open the Board", text: "See which sessions are running, waiting for input or finished." },
  { Icon: Eye, title: "Follow a session", text: "Choose a session to read its conversation and see file changes. New messages appear here as work continues." },
  { Icon: ShieldCheck, title: "Stop work if needed", text: "You can stop a task or deny a request. Starting work, sending messages and approving requests require full control." },
];

export function GettingStarted({ open, onOpenChange }: { open: boolean; onOpenChange(open: boolean): void }) {
  const canChat = useCan("chat");
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Getting started" description="ExUI connects to Codex or Antigravity on your Mac. Each conversation is called a session.">
      <ol className="space-y-4 py-2">
        {(canChat ? steps : viewerSteps).map(({ Icon, title, text }) => (
          <li key={title} className="flex items-start gap-3">
            <span className="grid size-10 shrink-0 place-items-center rounded-2xl bg-accent-soft text-accent">
              <Icon className="size-5" aria-hidden />
            </span>
            <div>
              <h3 className="font-semibold">{title}</h3>
              <p className="mt-0.5 text-[.84rem] leading-relaxed text-fg-muted">{text}</p>
            </div>
          </li>
        ))}
      </ol>
      <p className="mt-3 border-t border-edge pt-3 text-[.84rem] text-fg-muted">
        {canChat ? "Reopen a session from the sidebar. The Board shows what’s running and what needs your attention."
          : "To get full control, ask the Mac owner to change your access in Control Center → Devices."}
      </p>
      <div className="mt-5 flex flex-wrap items-center justify-between gap-2">
        <Button variant="ghost" onClick={() => {
          onOpenChange(false);
          useShortcutSheet.getState().setOpen(true);
        }}><Keyboard className="size-4" aria-hidden /> Keyboard shortcuts</Button>
        <Button variant="primary" onClick={() => onOpenChange(false)}>Got it</Button>
      </div>
    </Dialog>
  );
}
