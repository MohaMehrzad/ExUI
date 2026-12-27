// The markdown renderer is a security boundary (script in the UI = code execution on the Mac).
import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Markdown, safeUrl } from "@/components/markdown";

const PAYLOADS = [
  "<script>window.__pwned = 1</script>",
  '<img src=x onerror="window.__pwned=1">',
  '<iframe src="javascript:window.__pwned=1"></iframe>',
  "[click](javascript:window.__pwned=1)",
  "[click](JaVaScRiPt:window.__pwned=1)",
  "[click](data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==)",
  "[click](vbscript:msgbox(1))",
  "![x](javascript:window.__pwned=1)",
  '<a href="javascript:window.__pwned=1">x</a>',
  "<svg><script>window.__pwned=1</script></svg>",
  '<div style="background:url(javascript:alert(1))">x</div>',
];

describe("markdown sanitizer", () => {
  it.each(PAYLOADS)("renders %s inert", (payload) => {
    const { container } = render(<Markdown text={payload} />);
    expect(container.querySelector("script, iframe, svg, object, embed, [onerror], [style]")).toBeNull();
    for (const a of container.querySelectorAll("a")) expect(a.getAttribute("href") ?? "").toMatch(/^(https?:|mailto:|#|$)/);
    for (const img of container.querySelectorAll("img")) expect(img.getAttribute("src") ?? "").not.toMatch(/^javascript:/i);
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
  });

  it("shows raw HTML as text", () => {
    const { container } = render(<Markdown text={"before <b>bold</b> after"} />);
    expect(container.querySelector("b")).toBeNull();
    expect(container.textContent).toContain("<b>bold</b>");
  });

  it("keeps normal links and opens them safely", () => {
    const { container } = render(<Markdown text="[docs](https://example.com)" />);
    const a = container.querySelector("a")!;
    expect(a.getAttribute("href")).toBe("https://example.com");
    expect(a.getAttribute("rel")).toContain("noopener");
  });

  it("blocks remote images until clicked", () => {
    const { container } = render(<Markdown text="![t](https://tracker.example/p.png)" />);
    expect(container.querySelector("img")).toBeNull();
    expect(container.textContent).toContain("Open image from tracker.example");
    const link = container.querySelector("a")!;
    expect(link.href).toBe("https://tracker.example/p.png");
    expect(link.rel).toContain("noreferrer");
    expect(link.target).toBe("_blank");
  });

  it("allows only http(s)/mailto/# URLs", () => {
    expect(safeUrl("https://a.b")).toBe("https://a.b");
    expect(safeUrl("mailto:x@y.z")).toBe("mailto:x@y.z");
    expect(safeUrl("javascript:alert(1)")).toBe("");
    expect(safeUrl("file:///etc/passwd")).toBe("");
    expect(safeUrl("/api/sessions")).toBe("");
  });
});
