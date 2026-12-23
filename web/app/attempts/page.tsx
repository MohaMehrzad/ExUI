"use client";

import { useSearchParams } from "next/navigation";
import { Suspense } from "react";
import { AppShell } from "@/components/shell/app-shell";
import { HeaderSlot } from "@/components/shell/header-slot";
import { Compare } from "@/features/attempts/compare";

function AttemptsPage() {
  const id = useSearchParams().get("id");
  if (!id) return <p className="p-8 text-[13px] text-fg-muted">No attempts selected.</p>;
  return <Compare key={id} id={id} />;
}

export default function Page() {
  return (
    <AppShell header={<HeaderSlot />}>
      <Suspense>
        <AttemptsPage />
      </Suspense>
    </AppShell>
  );
}
