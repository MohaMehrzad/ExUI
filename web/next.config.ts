import type { NextConfig } from "next";

// Static export: the Rust server embeds `out/` and serves it (no Node at runtime).
const nextConfig: NextConfig = {
  output: "export",
  images: { unoptimized: true },
  trailingSlash: false,
  reactStrictMode: true,
  poweredByHeader: false,
  productionBrowserSourceMaps: false,
};

export default nextConfig;
