"use client";

import { Suspense } from "react";
import { AppShell } from "@/components/shell/app-shell";
import { HeaderSlot } from "@/components/shell/header-slot";
import { ControlCenter } from "@/features/control/shell";

export default function Page() {
  return (
    <AppShell header={<HeaderSlot />}>
      <Suspense>
        <ControlCenter />
      </Suspense>
    </AppShell>
  );
}
