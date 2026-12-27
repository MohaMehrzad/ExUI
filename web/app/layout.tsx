import type { Metadata, Viewport } from "next";
import { GeistMono } from "geist/font/mono";
import "@fontsource-variable/plus-jakarta-sans/wght.css";
import { Providers } from "@/components/providers";
import { displayPrefsScript } from "@/lib/display-prefs";
import "./globals.css";

export const metadata: Metadata = {
  title: "ExUI",
  description: "A workspace for Codex and Antigravity on your Mac",
  manifest: "/manifest.webmanifest",
  icons: { icon: "/icon.svg", apple: "/apple-touch-icon.png" },
  appleWebApp: { capable: true, title: "ExUI", statusBarStyle: "default" },
};

export const viewport: Viewport = {
  width: "device-width",
  initialScale: 1,
  viewportFit: "cover",
  // The field colour of each theme (--field-base in globals.css).
  themeColor: [
    { media: "(prefers-color-scheme: light)", color: "#f9f9f8" },
    { media: "(prefers-color-scheme: dark)", color: "#101215" },
  ],
};

// Applies the saved theme and display preferences before first paint (no flash). Allowed by the
// CSP via its hash, which the server computes from the built HTML.
export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en" className={GeistMono.variable} suppressHydrationWarning>
      <head>
        <script dangerouslySetInnerHTML={{ __html: displayPrefsScript }} />
      </head>
      {/* Default-deny backdrop sampling, including portals rendered outside the app shell. */}
      <body data-glass-skip="">
        <Providers>{children}</Providers>
      </body>
    </html>
  );
}
