// API types generated from Rust (ts-rs) + the CLI message shapes the UI renders.
export type { AnswerRequest } from "./generated/AnswerRequest";
export type { Capability } from "./generated/Capability";
export type { Check } from "./generated/Check";
export type { CliStatus } from "./generated/CliStatus";
export type { Device } from "./generated/Device";
export type { DirEntryInfo } from "./generated/DirEntryInfo";
export type { DirListing } from "./generated/DirListing";
export type { DoctorReport } from "./generated/DoctorReport";
export type { ExitInfo } from "./generated/ExitInfo";
export type { ExternalSession } from "./generated/ExternalSession";
export type { FileSuggestion } from "./generated/FileSuggestion";
export type { GitStatus } from "./generated/GitStatus";
export type { ImageInput } from "./generated/ImageInput";
export type { InputKind } from "./generated/InputKind";
export type { LaunchOptions } from "./generated/LaunchOptions";
export type { LiveStatus } from "./generated/LiveStatus";
export type { MeResponse } from "./generated/MeResponse";
export type { PushInfo } from "./generated/PushInfo";
export type { ExportedSession } from "./generated/ExportedSession";
export type { PendingCodeInfo } from "./generated/PendingCodeInfo";
export type { PendingInput } from "./generated/PendingInput";
export type { PtyInfo } from "./generated/PtyInfo";
export type { QueuedMessage } from "./generated/QueuedMessage";
export type { RunState } from "./generated/RunState";
export type { SessionDetail } from "./generated/SessionDetail";
export type { SessionEvent } from "./generated/SessionEvent";
export type { SessionItem } from "./generated/SessionItem";
export type { SessionSnapshot } from "./generated/SessionSnapshot";
export type { StartCodeResponse } from "./generated/StartCodeResponse";
export type { StartedSession } from "./generated/StartedSession";
export type { TranscriptPage } from "./generated/TranscriptPage";
export type { TurnResult } from "./generated/TurnResult";
export type { TeamOptions } from "./generated/TeamOptions";
export type { TeamCatalog } from "./generated/TeamCatalog";
export type { TeamRun } from "./generated/TeamRun";
export type { TeamRating } from "./generated/TeamRating";
export type { Workspace } from "./generated/Workspace";
export type { AuditEntry } from "./generated/AuditEntry";
export type { HistoryEntry } from "./generated/HistoryEntry";
export type { JobInfo } from "./generated/JobInfo";
export type { JobStatus } from "./generated/JobStatus";
export type { McpServer } from "./generated/McpServer";
export type { McpTool } from "./generated/McpTool";
export type { PatchOp } from "./generated/PatchOp";
export type { ResourceContent } from "./generated/ResourceContent";
export type { ResourceItem } from "./generated/ResourceItem";
export type { ResourceKind } from "./generated/ResourceKind";
export type { ResourceSource } from "./generated/ResourceSource";
export type { SavedSettings } from "./generated/SavedSettings";
export type { Scope } from "./generated/Scope";
export type { SettingsFile } from "./generated/SettingsFile";
export type { SettingsView } from "./generated/SettingsView";
export type { UsageRow } from "./generated/UsageRow";

/** Content blocks normalized by the ExUI driver and transcript reader. */
export type TextBlock = { type: "text"; text: string };
export type ThinkingBlock = { type: "thinking"; thinking: string; signature?: string };
export type ToolUseBlock = { type: "tool_use"; id: string; name: string; input: Record<string, unknown> };
export type ImageBlock = {
  type: "image";
  source: { type: "base64"; media_type: string; data: string } | { type: "url"; url: string };
};
export type ToolResultBlock = {
  type: "tool_result";
  tool_use_id: string;
  content?: string | Array<TextBlock | ImageBlock | { type: string }>;
  is_error?: boolean;
  truncated?: boolean;
};
export type ContentBlock = TextBlock | ThinkingBlock | ToolUseBlock | ImageBlock | ToolResultBlock | { type: string };

/** A transcript record (from the JSONL) or a live CLI message: both share this shape. */
export interface ChatRecord {
  planOutcome?: "approved" | "rejected";
  team?: import("./generated/TeamRun").TeamRun;
  type: "user" | "assistant" | "system" | string;
  uuid: string;
  clientUuid?: string;
  entrypoint?: string;
  turnId?: string;
  parentUuid?: string | null;
  timestamp?: string;
  subtype?: string;
  content?: string;
  level?: string;
  isMeta?: boolean;
  isCompactSummary?: boolean;
  isReplay?: boolean;
  parent_tool_use_id?: string | null;
  message?: {
    id?: string;
    role?: string;
    model?: string;
    content: string | ContentBlock[];
  };
  /** Client-side: sent by this tab, not yet echoed by the CLI. */
  optimistic?: boolean;
  /** A prior visit's live tail, pending verification by a new transcript page. */
  stale?: boolean;
}

export interface CommandInfo {
  name: string;
  skill?: boolean;
  description?: string;
  argumentHint?: string;
}
export type { ModelInfo } from "@/lib/control/queries";
export type { AttemptGroup } from "./generated/AttemptGroup";
export type { Attempt } from "./generated/Attempt";
export type { FileStat } from "./generated/FileStat";
export type { AttemptDiff } from "./generated/AttemptDiff";
export type { NewAttemptsRequest } from "./generated/NewAttemptsRequest";
