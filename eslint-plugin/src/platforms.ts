/** Platforms the release workflow builds a binary for (`.github/workflows/release.yml`). */
export const SUPPORTED = ["darwin-arm64", "darwin-x64", "linux-arm64", "linux-x64", "win32-x64"];

/** `circular-deps-analyzer`, with `.exe` on Windows. */
export function binaryName(platform: string = process.platform): string {
  return platform === "win32" ? "circular-deps-analyzer.exe" : "circular-deps-analyzer";
}
