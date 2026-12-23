// A search result's passage with the matched words marked (the server wraps them in U+E000 / U+E001,
// crates/cui-engine/src/history/indexer.rs). Rendered as text: nothing in it is markup.

const START = "";
const END = "";

export function SearchSnippet({ text, className }: { text: string; className?: string }) {
  const parts: { text: string; hit: boolean }[] = [];
  let rest = text.replace(/\s+/g, " ");
  while (rest) {
    const s = rest.indexOf(START);
    if (s < 0) {
      parts.push({ text: rest, hit: false });
      break;
    }
    if (s > 0) parts.push({ text: rest.slice(0, s), hit: false });
    const e = rest.indexOf(END, s + 1);
    const end = e < 0 ? rest.length : e;
    parts.push({ text: rest.slice(s + 1, end), hit: true });
    rest = e < 0 ? "" : rest.slice(e + 1);
  }
  return (
    <span className={className}>
      {parts.map((p, i) =>
        p.hit ? (
          <mark key={i} className="rounded-sm bg-accent/20 px-0.5 text-fg">
            {p.text}
          </mark>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </span>
  );
}
