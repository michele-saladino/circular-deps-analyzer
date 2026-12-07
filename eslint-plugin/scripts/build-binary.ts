// Builds the Rust analyzer in release mode and copies it to bin/<platform>-<arch>/.
// Pass a Rust target triple to cross-compile, e.g.
//   node scripts/build-binary.ts aarch64-unknown-linux-gnu linux-arm64
// Set CARGO_ZIGBUILD=1 to build with `cargo zigbuild` (zig as the linker), which
// cross-compiles to macOS from Linux.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { binaryName } from "../src/platforms.ts";

const packageDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
/** The Rust crate is the repository this package lives in. */
const crateDir = path.resolve(packageDir, "..");

const [target, platformArch = `${process.platform}-${process.arch}`] = process.argv.slice(2);

const subcommand = process.env.CARGO_ZIGBUILD === "1" ? "zigbuild" : "build";
const args = [subcommand, "--release", "--locked", "--manifest-path", path.join(crateDir, "Cargo.toml")];
if (target) args.push("--target", target);
execFileSync("cargo", args, { stdio: "inherit" });

const exe = binaryName(platformArch.split("-")[0]);
const built = path.join(crateDir, "target", ...(target ? [target] : []), "release", exe);
const destDir = path.join(packageDir, "bin", platformArch);
fs.mkdirSync(destDir, { recursive: true });
const dest = path.join(destDir, exe);
fs.copyFileSync(built, dest);
fs.chmodSync(dest, 0o755);
console.log(`Copied ${built} → ${dest}`);
