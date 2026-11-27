// prepublishOnly: refuses to publish unless bin/ has a binary for every supported platform.

import fs from "node:fs";
import { bundledBinaryPath } from "../src/binary.ts";
import { SUPPORTED } from "../src/platforms.ts";

const missing = SUPPORTED.filter((platformArch) => {
  const [platform, arch] = platformArch.split("-") as [string, string];
  return !fs.existsSync(bundledBinaryPath(platform, arch));
});

if (missing.length > 0) {
  console.error(`Missing analyzer binaries for: ${missing.join(", ")}`);
  console.error("Publish from the release workflow, which builds all of them.");
  process.exit(1);
}
console.log(`Binaries present for ${SUPPORTED.join(", ")}`);
