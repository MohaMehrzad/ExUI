// Pure state transitions for one session view: transcript pages, live events, snapshots and
// optimistic messages all merge here (unit-tested in session-reducer.test.ts).

import type {
  ChatRecord,
  CommandInfo,
  ExitInfo,
  ImageInput,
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

export interface Delivery {
  uuid: string;
  text: string;
  images: ImageInput[];
  state: "posting" | "accepted" | "started" | "cancelled" | "unknown";
}

export interface SessionState {
  id: string;
  loaded: boolean;
  error: string | null;
  historyWarning: string | null;
  records: Record<string, ChatRecord>;
  /** Only submissions originating in this tab. Never persisted. */
  deliveries: Delivery[];
  order: string[];
  /** UUIDs confirmed by at least one transcript page, excluding the live tail. */
  persisted: ReadonlySet<string>;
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
    historyWarning: null,
    records: {},
    deliveries: [],
    order: [],
    persisted: new Set(),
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
      (!incoming.team || existing.revision > incoming.team.revision ||
        (existing.revision === incoming.team.revision && existing.phase === "complete" && incoming.team.phase === "partial"))) {
    return { ...incoming, team: existing };
  }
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
  const exists = Object.hasOwn(s.records, rec.uuid);
  return {
    ...s,
    records: { ...s.records, [rec.uuid]: { ...mergeRecord(s.records[rec.uuid], rec), optimistic: false } },
    order: exists ? s.order : [...s.order, rec.uuid],
  };
}

function mergeRecord(old: ChatRecord | undefined, row: ChatRecord): ChatRecord {
  const current = latestReview(old?.team, row);
  return old?.planOutcome && !current.planOutcome && old.turnId === row.turnId
    ? { ...current, planOutcome: old.planOutcome }
    : current;
}

// Concurrent tools can finish out of order. Within the loaded window,
// place live tool pairs at the next common ID until the writer catches up.
// Never prepend calls from an older, unloaded turn.
function keepActiveTools(order: string[], replay: ChatRecord[], records: Record<string, ChatRecord>): string[] {
  const present = new Set(order);
  const before = new Map<string, string[]>();
  const unique = new Map(replay.filter((row) => row?.uuid && !row.stale).map((row) => [row.uuid, row]));
  let anchored = false;
  let pending: ChatRecord[] = [];
  for (const [id, row] of unique) {
    if (present.has(id)) {
      if (records[id]?.stale) records[id] = mergeRecord(records[id], row);
      if (pending.length) {
        before.set(id, pending.map((r) => r.uuid));
        for (const r of pending) records[r.uuid] = mergeRecord(records[r.uuid], r);
        pending = [];
      }
      anchored = true;
      continue;
    }
    if (!anchored && !(row.turnId && present.has(row.turnId))) continue;
    const blocks = row.message?.content;
    if (Array.isArray(blocks) && blocks.some((b) => b.type === "tool_use" || b.type === "tool_result")) pending.push(row);
  }
  return before.size ? order.flatMap((key) => [...(before.get(key) ?? []), key]) : order;
}

/** Persisted IDs belong to the branch returned by the server. A missing
 * persisted tail indicates a rollback, while an unseen live row can still
 * be waiting on the native writer. */
export function mergePage(s: SessionState, page: TranscriptPage, older: boolean): SessionState {
  const recs = page.records as ChatRecord[];
  const records = { ...s.records };
  const echoes = new Set<string>();
  const incoming = new Set<string>();
  for (const r of recs) {
    if (!r.uuid) continue;
    incoming.add(r.uuid);
    if (r.type === "user") echoes.add(r.clientUuid ?? r.uuid);
    records[r.uuid] = mergeRecord(records[r.uuid], r);
  }
  const deliveries = s.deliveries.filter((d) => !echoes.has(d.uuid));
  const visible = (id: string) => !incoming.has(id) && !(s.records[id]?.optimistic && echoes.has(id));
  const pageIds = [...incoming];
  if (older && !page.cursorReset) {
    // A replay may already have supplied one of these IDs out of order.
    const order = [...pageIds, ...s.order.filter(visible)];
    const persisted = new Set([...s.persisted, ...pageIds]);
    for (const id of echoes) if (records[id]?.optimistic) delete records[id];
    return { ...s, records, order, persisted, deliveries, historyWarning: page.warning ?? s.historyWarning, hasMore: page.hasMore, cursor: page.cursor };
  }
  const first = pageIds[0];
  const overlap = first && page.hasMore && s.persisted.has(first) ? s.order.indexOf(first) : -1;
  const prefix = overlap > 0 ? s.order.slice(0, overlap).filter((id) => s.persisted.has(id) && visible(id)) : [];
  const persisted = new Set([...prefix, ...pageIds]);
  const lastMatch = s.order.findLastIndex((id) => incoming.has(id));
  const live = s.order.filter((id, i) =>
    visible(id) && !s.persisted.has(id) && !s.records[id]?.stale && (i > lastMatch || s.records[id]?.optimistic),
  );
  const saved = [...prefix, ...pageIds, ...live];
  const running = s.live && (s.runState === "running" || s.runState === "awaiting_input");
  const order = running && lastMatch > 0
    ? keepActiveTools(saved, s.order.slice(0, lastMatch + 1).filter((id) => !s.persisted.has(id) || persisted.has(id)).map((key) => s.records[key]!), records)
    : saved;
  const keep = new Set(order);
  for (const id of s.order) if (!keep.has(id)) delete records[id];
  // Only seed an unopened chat. Refetches can arrive after a live init or a user choosing Default.
  const restore = !s.loaded && !s.live && !s.applied && s.model === null && s.effort === null;
  return {
    ...s,
    model: restore ? page.model ?? null : s.model,
    effort: restore ? page.effort ?? null : s.effort,
    loaded: true,
    error: null,
    historyWarning: page.warning ?? null,
    records,
    deliveries,
    persisted,
    order,
    hasMore: prefix.length ? s.hasMore : page.hasMore,
    cursor: prefix.length ? s.cursor : page.cursor,
  };
}

export function addOptimistic(s: SessionState, uuid: string, text: string, images: ImageInput[], source: "accepted" | "posting" | "queued" | "remote" = "accepted"): SessionState {
  if (s.team?.clientUuid === uuid && s.team.finishedAt !== null) return s;
  if (s.records[uuid] || s.order.some((id) => s.records[id]?.clientUuid === uuid)) return s;
  if (source !== "remote" && !s.deliveries.some((d) => d.uuid === uuid)) {
    s = { ...s, deliveries: [...s.deliveries, { uuid, text, images, state: source === "accepted" ? "accepted" : "posting" }] };
  }
  if (source === "queued") return s;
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

export function posted(s: SessionState, uuid: string): SessionState {
  if (!s.deliveries.some((d) => d.uuid === uuid && d.state === "posting")) return s;
  return { ...s, deliveries: s.deliveries.map((d) => d.uuid === uuid ? { ...d, state: "accepted" } : d) };
}

export function removeOptimistic(s: SessionState, uuid: string): SessionState {
  if (s.deliveries.some((d) => d.uuid === uuid)) s = { ...s, deliveries: s.deliveries.filter((d) => d.uuid !== uuid) };
  if (!s.records[uuid]?.optimistic) return s;
  const records = { ...s.records };
  delete records[uuid];
  return { ...s, records, order: s.order.filter((u) => u !== uuid) };
}

function recover(s: SessionState, uuid: string, state: "cancelled" | "unknown"): SessionState {
  const draft = s.deliveries.find((d) => d.uuid === uuid);
  const next = removeOptimistic(s, uuid);
  if (!draft) return next;
  return { ...next, deliveries: [...next.deliveries, { ...draft, state }] };
}

function commandStarted(s: SessionState, uuid: string): SessionState {
  const draft = s.deliveries.find((d) => d.uuid === uuid);
  if (!draft) return s;
  // These native RPCs have no correlated userMessage echo.
  if (!draft.images.length && /^(?:\/compact$|\/review(?: |$))/.test(draft.text.trim())) return removeOptimistic(s, uuid);
  return { ...s, deliveries: s.deliveries.map((d) => d.uuid === uuid ? { ...d, state: "started" } : d) };
}

function settleDeliveries(s: SessionState, offline: boolean): SessionState {
  let next = s;
  for (const d of s.deliveries) {
    if (s.queue.some((q) => q.uuid === d.uuid) || (s.team?.finishedAt === null && s.team.clientUuid === d.uuid)) continue;
    if (d.state === "started") next = removeOptimistic(next, d.uuid);
    else if (offline && d.state === "accepted") next = recover(next, d.uuid, "unknown");
  }
  return retireRemote(next);
}

function retireRemote(s: SessionState): SessionState {
  let next = s;
  for (const id of s.order) {
    if (!s.records[id]?.optimistic || s.deliveries.some((d) => d.uuid === id) || s.queue.some((q) => q.uuid === id)) continue;
    if (s.team?.clientUuid === id && s.team.finishedAt === null && !s.team.turnId) continue;
    next = removeOptimistic(next, id);
  }
  return next;
}

// Keep cached text readable if the next GET fails. A successful page can
// then drop a prior actor's rows even when they were never seen on disk.
function retireTail(s: SessionState): SessionState {
  let records = s.records;
  for (const id of s.order) {
    const row = records[id];
    if (!row || s.persisted.has(id) || row.optimistic || row.stale) continue;
    if (records === s.records) records = { ...records };
    records[id] = { ...row, stale: true };
  }
  return { ...s, records };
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
  command_uuid?: string;
  state?: string;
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
    case "command_lifecycle":
      if (!m.command_uuid) return s;
      if (m.state === "cancelled") return recover(s, m.command_uuid, "cancelled");
      if (m.state === "started") return commandStarted(s, m.command_uuid);
      return s;
    case "stream_event":
      return m.event ? applyStream(s, m.event) : s;
    case "assistant":
      return upsert({ ...s, thinkingTokens: null }, m);
    case "user":
      // The app-server assigns its own turn ID. Reconcile using the explicit client
      // correlation, never text (which can be identical across queued turns).
      return upsert(removeOptimistic(s, m.clientUuid ?? m.uuid), m);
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
    if (team.finishedAt !== null) {
      if (team.phase === "failed" || team.phase === "stopped") next = recover(s, team.clientUuid, "cancelled");
      else next = removeOptimistic(s, team.clientUuid);
    } else if (!team.turnId) next = addOptimistic(s, team.clientUuid, team.prompt, [], "remote");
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
    case "input_resolved": {
      const input = s.pending.find((p) => p.id === e.id);
      if (!input) return s;
      const pending = s.pending.filter((p) => p.id !== e.id);
      const tool = input.toolUseId;
      if (input.kind === "plan" && tool && (e.outcome === "allow" || e.outcome === "deny")) {
        const id = s.order.findLast((uuid) => {
          const content = s.records[uuid]?.message?.content;
          return Array.isArray(content) && content.some((b) => b.type === "tool_use" && "id" in b && b.id === tool && b.name === "ExitPlanMode");
        });
        if (id) {
          const row = { ...s.records[id]!, planOutcome: e.outcome === "allow" ? "approved" as const : "rejected" as const };
          return { ...s, pending, records: { ...s.records, [id]: row } };
        }
      }
      return { ...s, pending };
    }
    case "queue":
      return { ...s, queue: e.queue };
    case "turn_result":
      return { ...settleDeliveries(s, false), lastResult: e.result, draft: null, thinkingTokens: null, suggestion: null };
    case "notice":
      return e.level === "debug" ? s : withNotice(s, e.level, e.message);
    case "exited":
      return settleDeliveries(retireTail({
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
      }), true);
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
  if (s.applied?.epoch === snap.startedAt && s.applied.seq > snap.lastSeq) return s;
  const replaced = s.applied != null && s.applied.epoch !== snap.startedAt;
  if (snap.recent || s.applied?.epoch !== snap.startedAt) s = retireTail(s);
  const init = snap.init as SessionInit | null;
  let next: SessionState = {
    ...s,
    live: snap.state !== "exited",
    applied: { epoch: snap.startedAt, seq: snap.lastSeq },
    subagentSteps: snap.subagentSteps ? { ...s.subagentSteps, ...snap.subagentSteps } : s.subagentSteps,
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
  // Only the active turn can be ahead of disk. Do not replay prior
  // settings, approvals, counters, or chunks already in the snapshot.
  const recent = (snap.recent ?? []) as (SessionEvent & { seq?: number })[];
  const rows: CliMessage[] = [];
  const acknowledged = new Set<string>();
  for (const e of recent) {
    if (e.type === "cli") {
      const row = e.message as CliMessage;
      if (row.type === "user" || row.type === "assistant") {
        rows.push(row);
        if (row.type === "user") acknowledged.add(row.clientUuid ?? row.uuid);
        continue;
      }
    }
    if (s.applied?.epoch === snap.startedAt && e.seq != null && e.seq <= s.applied.seq) continue;
    next = applyEvent(next, e);
  }
  // Bulk-copy once, including on reconnect during a tool-heavy turn.
  if (rows.length) {
    const lastSaved = rows.findLastIndex((row) => s.persisted.has(row.uuid));
    const records = { ...next.records };
    const live = new Set<string>();
    for (const id of acknowledged) if (records[id]?.optimistic) delete records[id];
    for (const row of rows.slice(lastSaved + 1)) {
      if (!row.uuid) continue;
      records[row.uuid] = mergeRecord(records[row.uuid], row);
      live.add(row.uuid);
    }
    const order = next.order.filter((id) => records[id] && !live.has(id));
    const updated = [...order, ...live];
    const active = lastSaved > 0 && (snap.state === "running" || snap.state === "awaiting_input")
      ? keepActiveTools(updated, rows.slice(0, lastSaved + 1), records)
      : updated;
    next = { ...next, records, order: active, deliveries: next.deliveries.filter((d) => !acknowledged.has(d.uuid)) };
  }
  next = withTeam(next, snap.team ?? null);
  for (const m of snap.inflight as CliMessage[]) next = applyCli(next, m);
  return replaced || snap.state === "idle" || snap.state === "exited" ? settleDeliveries(next, true) : retireRemote(next);
}

export function setNotLive(s: SessionState): SessionState {
  return settleDeliveries(retireTail({ ...s, live: false, runState: s.runState === "exited" ? "exited" : "offline", pending: [], queue: [], draft: null, team: null }), true);
}
