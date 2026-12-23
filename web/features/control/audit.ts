// Plain-language names for audit log actions.

import { MODE_LABELS } from "@/lib/format";

const LABELS: Record<string, string> = {
  "settings.write": "Changed settings",
  "mcp.add": "Added an MCP server",
  "mcp.update": "Edited an MCP server",
  "mcp.remove": "Removed an MCP server",
  "mcp.toggle": "Turned an MCP server on/off",
  "mcp.logout": "Signed out of an MCP server",
  "secret.reveal": "Viewed a secret",
  "plugin.install": "Installed a plugin",
  "plugin.uninstall": "Uninstalled a plugin",
  "plugin.enable": "Enabled a plugin",
  "plugin.disable": "Disabled a plugin",
  "plugin.update": "Updated a plugin",
  "plugin.configure": "Configured a plugin",
  "marketplace.add": "Added a marketplace",
  "marketplace.remove": "Removed a marketplace",
  "file.create": "Created a file",
  "file.write": "Edited a file",
  "file.delete": "Deleted a file",
  "policy.remote": "Changed remote access",
  "account.logout": "Signed out of Codex",
  "background.action": "Managed a background session",
  "cli.update": "Updated Codex",
  "exui.check": "Checked for ExUI updates",
  "exui.enable": "Turned on automatic ExUI updates",
  "exui.disable": "Turned off automatic ExUI updates",
  "project.archive": "Archived inactive sessions",
  "device.approve": "Approved a device",
  "device.login_link": "Signed in with a link",
  "device.revoke": "Removed a device",
  "session.delete": "Deleted a session",
  "session.mode": "Changed a session's mode",
  "session.rewind": "Rewound files Codex changed",
  "permission.answer": "Answered Codex's request",
  "workspace.trust": "Trusted a folder",
  "workspace.untrust": "Stopped trusting a folder",
  "attempts.start": "Tried a prompt several ways",
  "attempts.keep": "Kept one of several attempts",
  "attempts.discard": "Discarded attempts",
  "push.subscribe": "Turned on push notifications",
  "push.unsubscribe": "Turned off push notifications",
};

export function auditLabel(action: string): string {
  return LABELS[action] ?? action.replace(/[._]/g, " ");
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export interface AuditDetail {
  /** What to show after the label, in plain words (null: nothing worth showing). */
  text: string | null;
  /** The session the action was about, when there is one (the row can link to it). */
  sessionId?: string;
}

/**
 * The server records ids next to the details (`permission.answer` is "<session> <tool> <outcome>").
 * Ids mean nothing to a person, so they become a link and the rest becomes words.
 */
export function auditDetail(action: string, detail: string | null | undefined): AuditDetail {
  if (!detail) return { text: null };
  const [first = "", ...rest] = detail.split(" ");
  const sessionId = UUID.test(first) ? first : undefined;
  switch (action) {
    case "permission.answer": {
      const [tool, outcome] = rest;
      const verb = outcome === "allow" ? "allowed" : outcome === "deny" ? "denied" : outcome;
      return { text: [tool, verb].filter(Boolean).join(" · ") || null, sessionId };
    }
    case "session.mode":
      return { text: rest[0] ? (MODE_LABELS[rest[0]] ?? rest[0]) : null, sessionId };
    case "session.rewind":
    case "session.delete":
      return { text: null, sessionId };
    case "attempts.keep":
      return { text: rest[0] ? `attempt ${rest[0]}` : null };
    case "attempts.start":
      return { text: rest.length >= 2 ? `${rest[0]?.replace("×", "")} ways in ${rest.slice(1).join(" ").replace(/\/Users\/[^/]+/g, "~")}` : null };
    case "attempts.discard":
      return { text: null };
    case "device.revoke":
      return { text: UUID.test(detail) ? null : detail };
    default:
      return { text: detail.replace(/\/Users\/[^/]+/g, "~") };
  }
}

