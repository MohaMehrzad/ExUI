import { ArrowLeft } from "lucide-react";
import Link from "next/link";
import { AccessPanel } from "@/components/access-panel";

export default function NotFound() {
  return (
    <AccessPanel>
      <h1 className="text-2xl font-semibold tracking-[-.04em]">Page not found</h1>
      <p className="mt-2 text-sm leading-relaxed text-fg-muted">This link may be incomplete or out of date. Open ExUI to find your sessions.</p>
      <Link href="/" className="action ink-action mt-5 inline-flex items-center gap-2 text-sm font-semibold hover:opacity-90">
        <ArrowLeft className="size-4" aria-hidden /> Back to ExUI
      </Link>
    </AccessPanel>
  );
}
