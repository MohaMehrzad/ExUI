"use client";

import { AppShell } from "@/components/shell/app-shell";
import { HeaderSlot } from "@/components/shell/header-slot";
import { Board } from "@/features/board/board";

export default function Page() {
  return (
    <AppShell header={<HeaderSlot />}>
      <Board />
    </AppShell>
  );
}
