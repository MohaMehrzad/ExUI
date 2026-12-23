"use client";

import { useQuery } from "@tanstack/react-query";
import { api, qs } from "@/lib/api";
import type { DoctorReport, MeResponse, SessionItem, Workspace } from "@/lib/types";

export function useMe() {
  return useQuery({ queryKey: ["me"], queryFn: () => api.get<MeResponse>("/api/auth/me"), staleTime: 60_000, retry: false });
}

export function useSessionsList(q?: string) {
  return useQuery({
    queryKey: ["sessions", q ?? ""],
    queryFn: () => api.get<SessionItem[]>(`/api/sessions${qs({ limit: 400, q })}`),
    placeholderData: (prev) => prev,
  });
}

export function useWorkspaces() {
  return useQuery({ queryKey: ["workspaces"], queryFn: () => api.get<Workspace[]>("/api/workspaces") });
}

export function useDoctor() {
  return useQuery({ queryKey: ["doctor"], queryFn: () => api.get<DoctorReport>("/api/system/doctor"), staleTime: 5 * 60_000 });
}
