"use client";

import { AlertTriangle, RotateCw } from "lucide-react";
import { Component, type ReactNode } from "react";

interface Props {
  /** What failed, for the fallback ("This message", "The session panel"). */
  what: string;
  children: ReactNode;
  /** A smaller, inline fallback (a transcript row) instead of a padded box. */
  compact?: boolean;
  /** Re-try automatically when this value changes (e.g. the row's content was updated). */
  resetKey?: unknown;
}

interface State {
  error: unknown;
  resetKey: unknown;
}

/**
 * Keeps one broken piece from taking the whole app down: a message Codex sent in an
 * unexpected shape shows a small note instead of a blank screen (and the draft you were typing
 * survives). React only offers this as a class component.
 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null, resetKey: this.props.resetKey };

  static getDerivedStateFromError(error: unknown): Partial<State> {
    return { error: error ?? new Error("Unknown error") };
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    // New content for the same slot: give it another try.
    if (props.resetKey !== state.resetKey) return { error: null, resetKey: props.resetKey };
    return null;
  }

  componentDidCatch(error: unknown) {
    console.warn(`[ExUI] ${this.props.what} failed to render`, error);
  }

  render() {
    if (!this.state.error) return this.props.children;
    const message = this.state.error instanceof Error ? this.state.error.message : String(this.state.error);
    const retry = () => this.setState({ error: null });
    return (
      <div
        role="alert"
        className={
          this.props.compact
            ? "flex items-center gap-2 rounded-control px-2 py-1.5 text-[12.5px] text-fg-muted"
            : "m-3 flex items-start gap-3 rounded-well border border-danger/25 bg-danger-soft px-4 py-3 text-[13px]"
        }
      >
        <AlertTriangle className="size-4 shrink-0 text-warn" aria-hidden />
        <div className="min-w-0 flex-1">
          <p className={this.props.compact ? undefined : "font-medium"}>{this.props.what} couldn&apos;t be shown.</p>
          {!this.props.compact && <p className="mt-0.5 break-words text-fg-muted">{message}</p>}
        </div>
        <button type="button" onClick={retry} className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-fg-muted hover:bg-hover hover:text-fg">
          <RotateCw className="size-3.5" aria-hidden /> Try again
        </button>
      </div>
    );
  }
}
