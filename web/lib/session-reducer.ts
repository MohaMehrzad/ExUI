// Pure state transitions for one session view: transcript pages, live events, snapshots and
// optimistic messages all merge here (unit-tested in session-reducer.test.ts).

import type {
  ChatRecord,
  CommandInfo,
  ExitInfo,
  ModelInfo,
  PendingInput,
  QueuedMessage,
  RunState,
  SessionEvent,
  SessionSnapshot,
  TeamRun,
  TranscriptPage,
  TurnResult,
} from "@/lib/types";

type MessageContent = NonNullable<ChatRecord["message"]>["content"];

export interface DraftBlock {
  type: string;
  text: string;
  name?: string;
  id?: string;
  done: boolean;
}

export interface Draft {
  messageId: string;
  blocks: DraftBlock[];
}

export interface Notice {
  id: number;
  level: string;
  message: string;
}

export interface Capabilities {
  commands?: CommandInfo[];
  models?: ModelInfo[];
  [k: string]: unknown;
}

export interface SessionState {
  id: string;
  loaded: boolean;
  error: string | null;
  records: Record<string, ChatRecord>;
  order: string[];
  hasMore: boolean;
  cursor: string | null;
  live: boolean;
  runState: RunState | "offline";
  permissionMode: string | null;
  model: string | null;
  effort: string | null;
  title: string | null;
  turnStartedAt: number | null;
  pending: PendingInput[];
  queue: QueuedMessage[];
  capabilities: Capabilities | null;
  slashCommands: string[];
  draft: Draft | null;
  thinkingTokens: number | null;
  /** tool_use id → number of subagent messages seen (live). */
  subagentSteps: Record<string, number>;
  lastResult: TurnResult | null;
  team: TeamRun | null;
  exit: ExitInfo | null;
  notices: Notice[];
  suggestion: string | null;
  /** Last live event applied: replays of events already in this state are skipped. */
  applied: { epoch: number; seq: number } | null;
}

export function emptySession(id: string): SessionState {
  return {
    id,
    loaded: false,
    error: null,
    records: {},
    order: [],
    hasMore: false,
    cursor: null,
    live: false,
    runState: "offline",
    permissionMode: null,
    model: null,
    effort: null,
    title: null,
    turnStartedAt: null,
    pending: [],
    queue: [],
    capabilities: null,
    slashCommands: [],
    draft: null,
    thinkingTokens: null,
    subagentSteps: {},
    lastResult: null,
    team: null,
    exit: null,
    notices: [],
    suggestion: null,
    applied: null,
  };
}

let noticeId = 0;

// A native echo or stale page can arrive after a reviewed answer or a user rating.
function latestReview(existing: TeamRun | undefined, incoming: ChatRecord): ChatRecord {
  if (existing && existing.messageId === incoming.uuid && existing.turnId === incoming.turnId &&
      (!incoming.team || existing.revision > incoming.team.revision)) return { ...incoming, team: existing };
  return incoming;
}

export function applyTeamRating(s: SessionState, run: TeamRun): SessionState {
  const id = run.messageId;
  if (!id) return s;
  const old = s.records[id];
  if (!old?.team || old.turnId !== run.turnId || old.team.revision >= run.revision) return s;
  return { ...s, records: { ...s.records, [id]: { ...old, team: run } } };
}

function upsert(s: SessionState, rec: ChatRecord): SessionState {
  if (!rec.uuid) return s;
  const exists = rec.uuid in s.records;
  return {
    ...s,
    records: { ...s.records, [rec.uuid]: { ...latestReview(s.records[rec.uuid]?.team, rec), optimistic: false } },
    order: exists ? s.order : [...s.order, rec.uuid],
  };
}

/** Merges a transcript page. `older` pages are prepended; the latest page is authoritative. */
export function mergePage(s: SessionState, page: TranscriptPage, older: boolean): SessionState {
  const recs = page.records as ChatRecord[];
  const records = { ...s.records };
  for (const r of recs) {
    if (!r.uuid) continue;
    records[r.uuid] = latestReview(records[r.uuid]?.team, r);
  }
  const pageIds = recs.map((r) => r.uuid).filter(Boolean);
  if (older) {
    const known = new Set(s.order);
    return { ...s, records, order: [...pageIds.filter((u) => !known.has(u)), ...s.order], hasMore: page.hasMore, cursor: page.cursor };
  }
  const inPage = new Set(pageIds);
  const firstIdx = pageIds[0] ? s.order.indexOf(pageIds[0]) : -1;
  const prefix = firstIdx > 0 ? s.order.slice(0, firstIdx).filter((u) => !inPage.has(u)) : [];
  const lastIdx = pageIds.length ? s.order.lastIndexOf(pageIds[pageIds.length - 1]!) : -1;
  // Live records newer than the page (the CLI writes the transcript slightly after streaming).
  const tail = (lastIdx >= 0 ? s.order.slice(lastIdx + 1) : s.order.filter((u) => s.records[u]?.optimistic)).filter(
    (u) => !inPage.has(u),
  );
  const order = [...prefix, ...pageIds, ...tail];
  // Only seed an unopened chat. Refetches can arrive after a live init or a user choosing Default.
  const restore = !s.loaded && !s.live && !s.applied && s.model === null && s.effort === null;
  return {
    ...s,
    model: restore ? page.model ?? null : s.model,
    effort: restore ? page.effort ?? null : s.effort,
    loaded: true,
    error: null,
    records,
    order,
    hasMore: firstIdx > 0 ? s.hasMore : page.hasMore,
    cursor: firstIdx > 0 ? s.cursor : page.cursor,
  };
}

export function addOptimistic(s: SessionState, uuid: string, text: string, images: { mediaType: string; data: string }[]): SessionState {
  if (s.team?.clientUuid === uuid && s.team.finishedAt !== null) return s;
  if (s.records[uuid] || s.order.some((id) => s.records[id]?.clientUuid === uuid)) return s;
  const content =
    images.length === 0
      ? text
      : [
          ...images.map((i) => ({ type: "image", source: { type: "base64", media_type: i.mediaType, data: i.data } })),
          ...(text.trim() ? [{ type: "text", text }] : []),
        ];
  const rec: ChatRecord = { type: "user", uuid, message: { role: "user", content: content as MessageContent }, optimistic: true };
  return { ...s, records: { ...s.records, [uuid]: rec }, order: s.order.includes(uuid) ? s.order : [...s.order, uuid] };
}

export function removeOptimistic(s: SessionState, uuid: string): SessionState {
  if (!s.records[uuid]?.optimistic) return s;
  const records = { ...s.records };
  delete records[uuid];
  return { ...s, records, order: s.order.filter((u) => u !== uuid) };
}

type StreamEvent = {
  type: string;
  index?: number;
  message?: { id?: string };
  content_block?: { type: string; name?: string; id?: string; text?: string };
  delta?: { type: string; text?: string; thinking?: string; partial_json?: string };
};

function applyStream(s: SessionState, ev: StreamEvent): SessionState {
  switch (ev.type) {
    case "message_start":
      return { ...s, draft: { messageId: ev.message?.id ?? "", blocks: [] } };
    case "content_block_start": {
      if (!s.draft || ev.index === undefined) return s;
      const blocks = [...s.draft.blocks];
      blocks[ev.index] = { type: ev.content_block?.type ?? "text", text: ev.content_block?.text ?? "", name: ev.content_block?.name, id: ev.content_block?.id, done: false };
      return { ...s, draft: { ...s.draft, blocks } };
    }
    case "content_block_delta": {
      if (!s.draft || ev.index === undefined) return s;
      const cur = s.draft.blocks[ev.index];
      if (!cur) return s;
      const add = ev.delta?.text ?? ev.delta?.thinking ?? ev.delta?.partial_json ?? "";
      const blocks = [...s.draft.blocks];
      blocks[ev.index] = { ...cur, text: cur.text + add };
      return { ...s, draft: { ...s.draft, blocks } };
    }
    case "content_block_stop": {
      if (!s.draft || ev.index === undefined || !s.draft.blocks[ev.index]) return s;
      const blocks = [...s.draft.blocks];
      blocks[ev.index] = { ...blocks[ev.index]!, done: true };
      return { ...s, draft: { ...s.draft, blocks } };
    }
    case "message_stop":
      return { ...s, draft: null };
    default:
      return s;
  }
}

interface SessionInit {
  model?: string;
  effort?: string | null;
  slash_commands?: string[];
}

type CliMessage = ChatRecord & SessionInit & {
  event?: StreamEvent;
  estimated_tokens?: number;
  rate_limit_info?: { status?: string; resetsAt?: number };
  suggestion?: string;
  attempt?: number;
  max_retries?: number;
  error?: unknown;
};

export function applyCli(s: SessionState, m: CliMessage): SessionState {
  if (m.parent_tool_use_id) {
    // A subagent's internal step: count it under its Task tool call.
    if (m.type === "assistant" || m.type === "user") {
      const k = m.parent_tool_use_id;
      return { ...s, subagentSteps: { ...s.subagentSteps, [k]: (s.subagentSteps[k] ?? 0) + 1 } };
    }
    return s;
  }
  switch (m.type) {
    case "stream_event":
      return m.event ? applyStream(s, m.event) : s;
    case "assistant":
      return upsert({ ...s, thinkingTokens: null }, m);
    case "user":
      // The app-server assigns its own turn ID. Reconcile using the explicit client
      // correlation, never text (which can be identical across queued turns).
      return upsert(m.clientUuid ? removeOptimistic(s, m.clientUuid) : s, m);
    case "system":
      switch (m.subtype) {
        case "init":
          return { ...s, model: m.model ?? s.model, effort: m.effort ?? null, slashCommands: m.slash_commands ?? s.slashCommands };
        case "compact_boundary":
        case "local_command":
        case "informational":
          return m.uuid ? upsert(s, m) : s;
        case "thinking_tokens":
          return { ...s, thinkingTokens: m.estimated_tokens ?? null };
        case "api_retry":
          return withNotice(s, "warning", `Codex's API had a hiccup — retrying (${m.attempt ?? "?"}/${m.max_retries ?? "?"})…`);
        default:
          return s;
      }
    case "result":
      return { ...s, thinkingTokens: null, draft: null };
    case "rate_limit_event": {
      const info = m.rate_limit_info;
      if (!info || info.status === "allowed") return s;
      const when = info.resetsAt ? new Date(info.resetsAt * 1000).toLocaleString() : "later";
      return withNotice(s, info.status === "rejected" ? "error" : "warning", info.status === "rejected" ? `You've hit your usage limit. It resets ${when}.` : `You're close to your usage limit (resets ${when}).`);
    }
    case "prompt_suggestion":
      return { ...s, suggestion: m.suggestion ?? null };
    default:
      return s;
  }
}

export function withNotice(s: SessionState, level: string, message: string): SessionState {
  const notices = [...s.notices.filter((n) => n.message !== message), { id: ++noticeId, level, message }].slice(-4);
  return { ...s, notices };
}

export function dismissNotice(s: SessionState, id: number): SessionState {
  return { ...s, notices: s.notices.filter((n) => n.id !== id) };
}

function withTeam(s: SessionState, team: TeamRun | null): SessionState {
  let next = s;
  if (team?.clientUuid) {
    if (team.finishedAt !== null) next = removeOptimistic(s, team.clientUuid);
    else if (!team.turnId) next = addOptimistic(s, team.clientUuid, team.prompt, []);
  }
  return { ...next, team };
}

export function applyEvent(s: SessionState, e: SessionEvent): SessionState {
  switch (e.type) {
    case "team":
      return withTeam(s, e.run);
    case "cli":
      return applyCli(s, e.message as CliMessage);
    case "state":
      return {
        ...s,
        live: e.state !== "exited",
        team: e.state === "running" && s.team?.finishedAt ? null : s.team,
        runState: e.state,
        permissionMode: e.permission_mode ?? s.permissionMode,
        model: e.model ?? s.model,
        title: e.title ?? s.title,
        turnStartedAt: e.turn_started_at,
        exit: e.state === "exited" ? s.exit : null,
      };
    case "capabilities":
      return { ...s, capabilities: e.capabilities as Capabilities };
    case "input_requested":
      return { ...s, pending: [...s.pending.filter((p) => p.id !== e.input.id), e.input] };
    case "input_resolved":
      return { ...s, pending: s.pending.filter((p) => p.id !== e.id) };
    case "queue":
      return { ...s, queue: e.queue };
    case "turn_result":
      return { ...s, lastResult: e.result, draft: null, thinkingTokens: null, suggestion: null };
    case "notice":
      return e.level === "debug" ? s : withNotice(s, e.level, e.message);
    case "exited":
      return {
        ...s,
        live: false,
        team: s.team?.finishedAt ? s.team : null,
        runState: "exited",
        exit: e.exit,
        pending: [],
        queue: [],
        draft: null,
        thinkingTokens: null,
        turnStartedAt: null,
      };
  }
}

export interface SeqEvent {
  epoch: number;
  seq: number;
  event: SessionEvent;
}

/**
 * Applies live events at most once each. Opening a session again replays its events from the
 * start (to recover what happened before the page loaded); the ones this state already contains
 * are skipped, so counters and notices don't double. `seq` restarts with each process (`epoch`).
 */
export function applyEvents(s: SessionState, events: SeqEvent[]): SessionState {
  let next = s;
  for (const { epoch, seq, event } of events) {
    const done = next.applied;
    if (done && done.epoch === epoch && seq <= done.seq) continue;
    next = { ...applyEvent(next, event), applied: { epoch, seq } };
  }
  return next;
}

export function applySnapshot(s: SessionState, snap: SessionSnapshot): SessionState {
  const init = snap.init as SessionInit | null;
  let next: SessionState = {
    ...s,
    live: snap.state !== "exited",
    runState: snap.state,
    permissionMode: snap.permissionMode,
    model: snap.model,
    effort: init?.effort ?? null,
    title: snap.title ?? s.title,
    turnStartedAt: snap.turnStartedAt,
    pending: snap.pending,
    queue: snap.queue,
    capabilities: (snap.capabilities as Capabilities | null) ?? s.capabilities,
    slashCommands: init?.slash_commands ?? s.slashCommands,
    lastResult: snap.lastResult,
    exit: snap.exit,
    draft: null,
  };
  next = withTeam(next, snap.team ?? null);
  for (const m of snap.inflight as CliMessage[]) next = applyCli(next, m);
  return next;
}

export function setNotLive(s: SessionState): SessionState {
  return { ...s, live: false, runState: s.runState === "exited" ? "exited" : "offline", pending: [], queue: [], draft: null, team: null };
}
