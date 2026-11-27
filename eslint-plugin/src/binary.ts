import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { SUPPORTED, binaryName } from "./platforms.ts";

/** The package root: this file is `src/binary.ts` or `dist/binary.js`. */
const packageDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

/** `bin/darwin-arm64/circular-deps-analyzer`, inside the package. */
export function bundledBinaryPath(
  platform: string = process.platform,
  arch: string = process.arch,
): string {
  return path.join(packageDir, "bin", `${platform}-${arch}`, binaryName(platform));
}

/**
 * The analyzer binary to run, in order of preference:
 * the rule's `binaryPath` option, the CIRCULAR_DEPS_ANALYZER_BIN environment variable,
 * then the binary shipped in this package for the current platform.
 */
export function findBinary(explicitPath?: string): string {
  const candidate = explicitPath || process.env.CIRCULAR_DEPS_ANALYZER_BIN || bundledBinaryPath();
  if (!fs.existsSync(candidate)) {
    throw new Error(
      `circular-deps: analyzer binary not found at ${candidate}. ` +
        `This package ships binaries for ${SUPPORTED.join(", ")}; ` +
        `on other platforms build circular-deps-analyzer yourself and point the ` +
        `\`binaryPath\` rule option or CIRCULAR_DEPS_ANALYZER_BIN at it.`,
    );
  }
  return candidate;
}
