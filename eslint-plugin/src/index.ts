import { createRequire } from "node:module";
import type { ESLint, Linter } from "eslint";
import noCycle from "./no-cycle.ts";

export type { Options } from "./no-cycle.ts";

const { version } = createRequire(import.meta.url)("../package.json") as { version: string };

const plugin = {
  meta: { name: "@michele-saladino/eslint-plugin-circular-deps", version },
  rules: { "no-cycle": noCycle },
  configs: {} as { recommended: Linter.Config },
} satisfies ESLint.Plugin;

// Flat config: `circularDeps.configs.recommended`.
plugin.configs.recommended = {
  name: "circular-deps/recommended",
  plugins: { "circular-deps": plugin },
  rules: { "circular-deps/no-cycle": "error" },
};

export default plugin;
