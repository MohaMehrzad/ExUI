"use client";

// Markdown for model and repository output. This is a security boundary: any script that ran
// here could drive the local API (= run code on the Mac). So: no raw HTML (react-markdown escapes
// it unless rehype-raw is added — never add it), only http(s)/mailto links, and remote images are
// blocked until the user clicks them.

import { memo } from "react";
import ReactMarkdown, { defaultUrlTransform, type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { ImageOff } from "lucide-react";
import { CodeBlock } from "@/components/code-block";

const SAFE_PROTOCOL = /^(https?:|mailto:)/i;

type MdNode = { type: string; children?: MdNode[] };
/** Shows raw HTML from the model as literal text instead of dropping it (never renders it). */
function remarkHtmlAsText() {
  return (tree: MdNode) => {
    const walk = (n: MdNode) => {
      if (n.type === "html") n.type = "text";
      n.children?.forEach(walk);
    };
    walk(tree);
  };
}

export function safeUrl(url: string): string {
  const cleaned = defaultUrlTransform(url);
  if (!cleaned) return "";
  if (SAFE_PROTOCOL.test(cleaned) || cleaned.startsWith("#")) return cleaned;
  return "";
}

function BlockedImage({ src, alt }: { src: string; alt: string }) {
  if (!src) return null;
  let url: URL;
  try {
    url = new URL(src);
  } catch {
    return null;
  }
  if (!["https:", "http:"].includes(url.protocol) || url.username || url.password) return null;
  // Never fetch model-supplied URLs in the app. The browser opens the
  // individual image only after an explicit action, with no referring page.
  return (
    <a
      href={url.href}
      target="_blank"
      rel="noopener noreferrer nofollow"
      referrerPolicy="no-referrer"
      title={alt || undefined}
      className="inline-flex items-center gap-2 rounded-lg border border-dashed border-line-strong px-3 py-2 text-[13px] text-fg-muted hover:bg-subtle"
    >
      <ImageOff className="size-4" aria-hidden /> Open image from {url.host} in a new tab
    </a>
  );
}

const components: Components = {
  a({ href, children }) {
    const url = safeUrl(href ?? "");
    if (!url) return <span>{children}</span>;
    return (
      <a href={url} target="_blank" rel="noopener noreferrer nofollow">
        {children}
      </a>
    );
  },
  img({ src, alt }) {
    const raw = typeof src === "string" ? src : "";
    const url = raw.startsWith("data:image/") && !raw.startsWith("data:image/svg") ? raw : safeUrl(raw);
    return <BlockedImage src={url} alt={alt ?? ""} />;
  },
  pre({ children }) {
    return <>{children}</>;
  },
  code({ className, children }) {
    const text = String(children ?? "");
    const lang = /language-([\w+#.-]+)/.exec(className ?? "")?.[1];
    const isBlock = !!lang || text.includes("\n");
    if (!isBlock) return <code>{children}</code>;
    return <CodeBlock code={text.replace(/\n$/, "")} lang={lang} />;
  },
};

export const Markdown = memo(function Markdown({ text, className }: { text: string; className?: string }) {
  return (
    <div className={className ?? "prose-chat"} dir="auto">
      <ReactMarkdown remarkPlugins={[remarkGfm, remarkHtmlAsText]} components={components} urlTransform={safeUrl}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
