// Lossless editing of Markdown files with YAML frontmatter (agents, skills, commands, output
// styles, rules). Forms change individual fields; everything else — unknown keys, comments,
// block scalars, key order, the body — is kept as it was.

import { isScalar, isSeq, parseDocument, type Document } from "yaml";

export interface MarkdownDoc {
  /** Parsed frontmatter, or null when the file has none (or it couldn't be parsed). */
  doc: Document | null;
  /** The exact original frontmatter block (fences included) while it is unchanged. */
  head: string | null;
  fences?: { opening: string; closing: string };
  body: string;
  /** YAML syntax error, if the frontmatter couldn't be parsed. */
  error: string | null;
}

// A fence starts at column zero. Consume whole lines so trailing dashes in
// an unquoted scalar (or indented dashes inside a block) cannot end the YAML.
const FENCE = /^(\uFEFF?---[ \t]*\r?\n)((?:[^\n]*\n)*?)(---[ \t]*(?:\r?\n|$))/;

export function parseMarkdown(text: string): MarkdownDoc {
  const m = FENCE.exec(text);
  if (!m) return { doc: null, head: null, body: text, error: null };
  const head = m[0];
  const body = text.slice(head.length);
  const doc = parseDocument(m[2] ?? "");
  const firstError = doc.errors[0];
  if (firstError) return { doc: null, head, body, error: firstError.message.split("\n")[0] ?? "Invalid YAML" };
  return { doc, head, fences: { opening: m[1]!, closing: m[3]! }, body, error: null };
}

/** A top-level field as plain JS. */
export function getField(md: MarkdownDoc, key: string): unknown {
  const v = md.doc?.get(key);
  return v && typeof v === "object" && "toJSON" in v ? (v as { toJSON(): unknown }).toJSON() : v;
}

export function getString(md: MarkdownDoc, key: string): string {
  const v = getField(md, key);
  return v == null ? "" : String(v);
}

/** A list field written either as `a, b` or as a YAML list. */
export function getList(md: MarkdownDoc, key: string): string[] {
  const v = getField(md, key);
  if (Array.isArray(v)) return v.map(String).filter(Boolean);
  if (typeof v === "string")
    return v
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
  return [];
}

/**
 * Sets top-level fields; `undefined`, "" or [] removes the key. Existing scalars keep their style
 * (e.g. a `>` block description stays a block); lists keep their form (comma string vs YAML list).
 */
export function setFields(md: MarkdownDoc, patch: Record<string, unknown>): MarkdownDoc {
  if (md.error) throw new Error("Fix the file's frontmatter first.");
  const doc = md.doc ? (md.doc.clone() as Document) : parseDocument("");
  if (!doc.contents) doc.contents = doc.createNode({}) as never;
  for (const [key, value] of Object.entries(patch)) {
    const empty = value === undefined || value === null || value === "" || (Array.isArray(value) && value.length === 0);
    if (empty) {
      doc.delete(key);
      continue;
    }
    const node = doc.get(key, true);
    if (Array.isArray(value)) {
      if (isScalar(node) && typeof node.value === "string") node.value = value.join(", ");
      else if (isSeq(node)) {
        const seq = doc.createNode(value);
        if (isSeq(seq)) seq.flow = node.flow;
        doc.set(key, seq);
      } else doc.set(key, value.join(", "));
    } else if (isScalar(node) && (typeof value !== "object" || value === null)) {
      node.value = value;
    } else {
      doc.set(key, doc.createNode(value));
    }
  }
  const edited: MarkdownDoc = { ...md, doc, head: null, error: null };
  // For an existing scalar, edit only the value span. YAML's serializer can
  // otherwise reformat unrelated keys or change the indentation of a block.
  const keys = Object.keys(patch);
  if (md.head && md.fences && keys.length === 1) {
    const key = keys[0]!;
    const before = md.doc?.get(key, true);
    const after = doc.get(key, true);
    if (isScalar(before) && before.range && isScalar(after)) {
      const fresh = serializeMarkdown(edited);
      const value = parseMarkdown(fresh).doc?.get(key, true);
      if (isScalar(value) && value.range && value.value === after.value) {
        const start = md.fences.opening.length;
        const replacement = fresh.slice(start + value.range[0], start + value.range[1]);
        const head = md.head.slice(0, start + before.range[0]) + replacement + md.head.slice(start + before.range[1]);
        const parsed = parseMarkdown(head + md.body);
        if (parsed.head === head && !parsed.error && parsed.doc?.get(key) === after.value) return parsed;
      }
    }
  }
  return edited;
}

export function setBody(md: MarkdownDoc, body: string): MarkdownDoc {
  return { ...md, body };
}

/** Back to file text. Untouched documents are returned byte-for-byte. */
export function serializeMarkdown(md: MarkdownDoc): string {
  if (md.head !== null) {
    const separator = md.body && !md.head.endsWith("\n") ? (md.head.includes("\r\n") ? "\r\n" : "\n") : "";
    return md.head + separator + md.body;
  }
  if (!md.doc) return md.body;
  const yaml = md.doc.toString({ lineWidth: 0 });
  if (!yaml || yaml.trim() === "{}") return md.body;
  const eol = (md.fences?.opening ?? md.body).includes("\r\n") ? "\r\n" : "\n";
  const opening = md.fences?.opening ?? "---" + eol;
  let closing = md.fences?.closing ?? "---" + eol;
  if (md.body && !closing.endsWith("\n")) closing += eol;
  return opening + yaml.replace(/\r?\n/g, eol) + closing + md.body;
}

/** Validates a frontmatter `name` the way Codex expects (lowercase, digits, dashes). */
export function validName(name: string): boolean {
  return /^[a-z0-9][a-z0-9-_]{0,63}$/.test(name);
}

export function slugify(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9-_]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
}
