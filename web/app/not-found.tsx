import Link from "next/link";

export default function NotFound() {
  return (
    <main className="flex min-h-dvh flex-col items-center justify-center gap-3 px-6 text-center">
      <p className="text-[15px] font-medium">This page doesn&apos;t exist.</p>
      <Link href="/" className="text-[13.5px] text-accent underline-offset-2 hover:underline">
        Back to ExUI
      </Link>
    </main>
  );
}
