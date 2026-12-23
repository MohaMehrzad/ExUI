"use client";

// The root layout itself failed: this replaces it, so it brings its own <html> and <body> and
// uses no app styles that might be the cause. Plain colours that read in light and dark.

export default function GlobalError({ error, retry }: { error: unknown; retry: () => void }) {
  const message = error instanceof Error ? error.message : String(error);
  return (
    <html lang="en">
      <body style={{ margin: 0, fontFamily: "system-ui, sans-serif", background: "#0b0d12", color: "#e6e8ee" }}>
        <main style={{ minHeight: "100dvh", display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", gap: 12, padding: 24, textAlign: "center" }}>
          <p style={{ fontSize: 15, fontWeight: 600, margin: 0 }}>ExUI couldn&apos;t start this page.</p>
          <p style={{ fontSize: 13, opacity: 0.75, maxWidth: 480, margin: 0, wordBreak: "break-word" }}>{message}</p>
          <div style={{ display: "flex", gap: 16, fontSize: 13.5 }}>
            <button type="button" onClick={() => retry()} style={{ background: "none", border: 0, color: "#8ab4ff", cursor: "pointer", font: "inherit", padding: 0 }}>
              Try again
            </button>
            <button type="button" onClick={() => location.reload()} style={{ background: "none", border: 0, color: "#e6e8ee", opacity: 0.75, cursor: "pointer", font: "inherit", padding: 0 }}>
              Reload ExUI
            </button>
          </div>
        </main>
      </body>
    </html>
  );
}
