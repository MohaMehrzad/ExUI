"use client";

// The old Settings page now lives in the Control Center; keep old links and bookmarks working.

import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect } from "react";
import { Spinner } from "@/components/ui";

const TAB_TO_SECTION: Record<string, string> = { general: "appearance", devices: "devices", codex: "advanced", about: "advanced" };

function Redirect() {
  const params = useSearchParams();
  const router = useRouter();
  useEffect(() => {
    const section = TAB_TO_SECTION[params.get("tab") ?? ""] ?? "appearance";
    router.replace(`/control?section=${section}`);
  }, [params, router]);
  return (
    <div className="flex h-dvh items-center justify-center">
      <Spinner />
    </div>
  );
}

export default function Page() {
  return (
    <Suspense>
      <Redirect />
    </Suspense>
  );
}
