export function Logo({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={className ?? "size-5"} aria-hidden>
      <rect x="1.5" y="1.5" width="21" height="21" rx="6.5" className="fill-fg" />
      <path d="M8 9.2 11.2 12 8 14.8M12.6 15.2h3.6" className="stroke-field" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" fill="none" />
    </svg>
  );
}
