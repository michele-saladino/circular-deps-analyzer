import { describe, it } from "node:test";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { RuleTester } from "eslint";
import rule from "../src/no-cycle.ts";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const fixtures = path.join(path.dirname(fileURLToPath(import.meta.url)), "fixtures");
const ruleTester = new RuleTester({
  languageOptions: { ecmaVersion: "latest", sourceType: "module" },
});

const cycleRoot = path.join(fixtures, "cycle");
const cleanRoot = path.join(fixtures, "clean");

ruleTester.run("no-cycle", rule, {
  valid: [
    {
      filename: path.join(cleanRoot, "x.js"),
      code: "import { y } from './y';\nexport const x = 1;\n",
      options: [{ root: cleanRoot }],
    },
    {
      name: "files outside the root are skipped",
      filename: path.join(fixtures, "outside.js"),
      code: "import './cycle/a';",
      options: [{ root: cycleRoot }],
    },
  ],
  invalid: [
    {
      filename: path.join(cycleRoot, "a.js"),
      code: "import { b } from './sub/b';\nexport const a = 1;\n",
      options: [{ root: cycleRoot }],
      errors: [
        {
          messageId: "cycle",
          line: 1,
          column: 19,
          data: { specifier: "./sub/b", chain: "a.js → sub/b.js → sub/c.js → a.js" },
        },
      ],
    },
    {
      name: "require() is reported too",
      filename: path.join(cycleRoot, "sub", "c.js"),
      code: "const a = require('../a');\nexports.c = 3;\n",
      options: [{ root: cycleRoot }],
      languageOptions: { sourceType: "commonjs" },
      errors: [
        {
          messageId: "cycle",
          data: { specifier: "../a", chain: "sub/c.js → a.js → sub/b.js → sub/c.js" },
        },
      ],
    },
  ],
});
