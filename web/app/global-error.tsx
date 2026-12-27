"use client";

// The root layout itself failed: this replaces it, so it brings its own <html> and <body> and
// uses no app styles that might be the cause. Plain colours that read in light and dark.

export default function GlobalError({ error, retry }: { error: unknown; retry: () => void }) {
  const message = error instanceof Error ? error.message : String(error);
  const action = { borderRadius: 30, minHeight: 44, padding: "10px 18px", border: "1px solid", cursor: "pointer", font: "inherit", fontWeight: 600 };
  return (
    <html lang="en">
      <body style={{ margin: 0, fontFamily: "system-ui, sans-serif", colorScheme: "light dark", background: "Canvas", color: "CanvasText" }}>
        <main style={{ minHeight: "100dvh", boxSizing: "border-box", display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", gap: 18, padding: 24, textAlign: "center" }}>
          <h1 style={{ fontSize: 24, letterSpacing: "-.03em", margin: 0 }}>ExUI couldn’t start this page</h1>
          <p style={{ margin: 0 }}>Try again. If this keeps happening, reload ExUI.</p>
          {message && (
            <details style={{ maxWidth: 480, fontSize: 14, overflowWrap: "anywhere" }}>
              <summary style={{ padding: 8, cursor: "pointer" }}>Error details</summary>
              <p style={{ margin: 0, overflow: "auto", maxHeight: "30dvh" }}>{message}</p>
            </details>
          )}
          <div style={{ display: "flex", flexWrap: "wrap", justifyContent: "center", gap: 12, fontSize: 14 }}>
            <button type="button" onClick={() => retry()} style={{ ...action, background: "CanvasText", color: "Canvas" }}>
              Try again
            </button>
            <button type="button" onClick={() => location.reload()} style={{ ...action, background: "Canvas", color: "CanvasText" }}>
              Reload ExUI
            </button>
          </div>
        </main>
      </body>
    </html>
  );
}
