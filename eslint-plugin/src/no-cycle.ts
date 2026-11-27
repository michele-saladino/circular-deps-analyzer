import path from "node:path";
import type { Rule } from "eslint";
import type { Node } from "estree";
import { analyze, toPosix } from "./analyze.ts";
import { findBinary } from "./binary.ts";

export interface Options {
  /** Folder to analyze, relative to ESLint's working directory. Default: the working directory. */
  root?: string;
  /** A `circular-deps-analyzer` binary to use instead of the bundled one. */
  binaryPath?: string;
  /** How long an analysis is reused, in milliseconds. Default: 5000. */
  cacheMs?: number;
}

/** A string literal naming a module, e.g. the `'./a'` in `import x from './a'`. */
type SourceLiteral = Node & { type: "Literal"; value: string };

function isSourceLiteral(node: unknown): node is SourceLiteral {
  const n = node as { type?: string; value?: unknown } | null | undefined;
  return n?.type === "Literal" && typeof n.value === "string";
}

const rule: Rule.RuleModule = {
  meta: {
    type: "problem",
    docs: {
      description: "Disallow imports that create a circular dependency between project files",
    },
    schema: [
      {
        type: "object",
        properties: {
          root: { type: "string" },
          binaryPath: { type: "string" },
          cacheMs: { type: "integer", minimum: 0 },
        },
        additionalProperties: false,
      },
    ],
    messages: {
      cycle: "Import of '{{specifier}}' creates a circular dependency: {{chain}}",
      cycleNoImport: "This file is part of a circular dependency: {{reason}}",
    },
  },

  create(context) {
    const options: Options = context.options[0] ?? {};
    const root = path.resolve(context.cwd, options.root ?? ".");
    const filename = context.filename;
    const relative = path.relative(root, filename);
    if (!path.isAbsolute(filename) || relative.startsWith("..") || path.isAbsolute(relative)) {
      return {};
    }
    const file = toPosix(relative);

    /** Every string that names a module in this file, with the node to report on. */
    const sources: SourceLiteral[] = [];
    const addSource = (node: unknown) => {
      if (isSourceLiteral(node)) sources.push(node);
    };

    // TypeScript-only nodes are not in ESTree's types, so they are matched by name.
    const typescriptVisitors: Record<string, (node: any) => void> = {
      // `import x = require('a')`
      TSExternalModuleReference: (node) => addSource(node.expression),
      // `import('a').Type`
      TSImportType: (node) =>
        addSource(node.argument?.type === "TSLiteralType" ? node.argument.literal : node.argument),
    };

    return {
      ImportDeclaration: (node) => addSource(node.source),
      ExportNamedDeclaration: (node) => addSource(node.source),
      ExportAllDeclaration: (node) => addSource(node.source),
      ImportExpression: (node) => addSource(node.source),
      CallExpression(node) {
        if (node.callee.type === "Identifier" && node.callee.name === "require") {
          addSource(node.arguments[0]);
        }
      },
      ...typescriptVisitors,

      "Program:exit"(program) {
        const binary = findBinary(options.binaryPath);
        const groups = analyze(binary, root, options.cacheMs ?? 5000);

        for (const group of groups) {
          if (!group.files.includes(file)) continue;

          const reported = new Set<string>();
          let any = false;
          for (const steps of group.loops) {
            const index = steps.findIndex((step) => step.from === file);
            if (index === -1) continue;
            const step = steps[index]!;
            if (reported.has(step.specifier)) continue;
            reported.add(step.specifier);

            // Rotate the loop so it starts at this file: a.js → b.js → c.js → a.js
            const rotated = [...steps.slice(index), ...steps.slice(0, index)];
            const chain = [file, ...rotated.map((s) => s.to)].join(" → ");

            for (const node of sources.filter((n) => n.value === step.specifier)) {
              context.report({ node, messageId: "cycle", data: { specifier: step.specifier, chain } });
              any = true;
            }
          }

          // The analyzer saw an import the parser did not (e.g. inside a template).
          if (!any) {
            context.report({
              node: program,
              loc: { line: 1, column: 0 },
              messageId: "cycleNoImport",
              data: { reason: group.reason },
            });
          }
        }
      },
    };
  },
};

export default rule;
