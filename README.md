# circular-deps-analyzer

A fast command-line tool that finds circular dependencies (import cycles) between the files of a project. It supports JavaScript, TypeScript, Vue, Python and Rust, and tells you exactly which imports form each loop.

It also powers [`eslint-plugin-circular-deps`](eslint-plugin/README.md), which reports the same cycles as ESLint errors.

## Install

You need [Rust](https://rustup.rs) (edition 2024, so Rust 1.85 or newer).

```sh
# Build and install the binary into ~/.cargo/bin
cargo install --path .

# Or just build it; the binary ends up in target/release/circular-deps-analyzer
cargo build --release
```

## Quick start

Point it at your project folder:

```sh
circular-deps-analyzer src
```

If there are cycles, you get one group per set of files that depend on each other, with the import chain that causes it:

```
Found 1 group of files with circular dependencies (3 source files analyzed):

1.
   a.js
   sub/b.js
   sub/c.js
   Why: a.js imports sub/b.js (`./sub/b`), which imports sub/c.js (`./c`), which imports a.js (`../a`).
```

Each step shows the file, the file it imports, and in backticks the import as written in the source, so you can find the line to change.

If there are none:

```
No circular dependencies found (2 source files analyzed).
```

## Usage

```
circular-deps-analyzer [OPTIONS] <PATHS>...
```

`PATHS` are files and/or directories to analyze:

- Directories are scanned recursively and respect `.gitignore`, so `node_modules`, `target`, virtualenvs and the like are skipped as long as they are ignored.
- Files given by name are always analyzed, even if ignored.
- Only imports between the selected files count. Imports to other files, external packages (`react`, `serde`, `os`...) and anything that can't be resolved are ignored.

| Option | Meaning |
|---|---|
| `--root <DIR>` | Project root, used to resolve imports (`tsconfig.json` paths, Python packages, Rust `crate::`) and to print paths relative to it. Defaults to the directory itself when you pass a single directory, otherwise the current directory. |
| `-l`, `--list` | Also print every analyzed file with its language, imports (and the file each one resolves to) and exports. Useful to check how imports are being resolved. |
| `-v`, `--verbose` | With `--list`, also list files the tool doesn't support. |
| `--json[=<FILE>]` | Save the cycles as JSON instead of printing them. Without a value it writes `circular-deps.json` in the current folder; `--json=out/report.json` chooses the path (missing folders are created); `--json=-` prints the JSON to stdout. Note the `=`: `--json out.json` doesn't work. |
| `-h`, `--help` | Show help. |
| `-V`, `--version` | Show the version. |

### Examples

```sh
# Whole project
circular-deps-analyzer .

# Only the frontend, but resolve aliases from the tsconfig.json at the repo root
circular-deps-analyzer web/src --root .

# Just a few files (only the imports among them are checked)
circular-deps-analyzer src/a.ts src/b.ts src/c.ts

# See how each import is resolved
circular-deps-analyzer src --list

# Report for another tool
circular-deps-analyzer src --json=-
```

### Exit codes

| Code | Meaning |
|---|---|
| `0` | No circular dependencies |
| `1` | At least one cycle found |
| `2` | Error (a path doesn't exist, `--root` isn't a directory, the JSON file can't be written...) |

This makes it easy to use in CI:

```sh
circular-deps-analyzer src || exit 1
```

### JSON output

`--json` produces an array with one object per group:

```json
[
  {
    "files": ["a.js", "sub/b.js", "sub/c.js"],
    "loops": [
      [
        { "from": "a.js", "to": "sub/b.js", "specifier": "./sub/b" },
        { "from": "sub/b.js", "to": "sub/c.js", "specifier": "./c" },
        { "from": "sub/c.js", "to": "a.js", "specifier": "../a" }
      ]
    ],
    "reason": "a.js imports sub/b.js (`./sub/b`), which imports sub/c.js (`./c`), which imports a.js (`../a`)."
  }
]
```

- `files`: every file in the group, relative to the root.
- `loops`: the import chains that connect them. A group can need more than one loop to cover all of its files. Each step is one import: `from` imports `to` by writing `specifier`.
- `reason`: the same loops as a sentence, as shown in the normal output.

## Supported languages

| Language | Extensions | Imports detected | How imports are resolved |
|---|---|---|---|
| JavaScript / TypeScript | `.js` `.jsx` `.mjs` `.cjs` `.ts` `.tsx` `.mts` `.cts` | `import`, `export ... from`, `require()`, dynamic `import()`, `import x = require()`, `import type` | Relative paths (`./a`, `../b`), with or without extension, `.js` written for a `.ts` file, directory `index` files; `paths` and `baseUrl` from `tsconfig.json` / `jsconfig.json` at the root; `@/` → `src/` |
| Vue | `.vue` | Imports in `<script>` and `<script setup>`, plus `src="..."` on `<script>`, `<style>` and `<template>` | Same as JavaScript / TypeScript |
| Python | `.py` | `import a.b`, `from a import b`, relative `from . import x` / `from ..pkg import y` | `a.b` → `a/b.py` or `a/b/__init__.py`, looked up in the root and in `src/`; relative imports start from the importing file's package |
| Rust | `.rs` | `use` statements (including `pub use` and nested `{...}` groups) | `crate::`, `self::`, `super::` paths to the module file they name (`crate::lang::js::parse` → `src/lang/js.rs`) |

Comments are ignored, so commented-out imports don't count. Some language-specific notes:

- **Rust**: `mod x;` declarations are not treated as imports, because a child module using its parent through `super::` is normal Rust. `use` inside inline modules such as `mod tests { use super::*; }` is skipped too.
- **Python**: imports written inside docstrings are ignored. `from a import SomeClass` resolves to module `a` when `SomeClass` isn't a submodule.

The analysis works on the text of the files with pattern matching, not a full compiler, so unusual syntax (for example an import path built at runtime) won't be seen.

## ESLint plugin

To see cycles directly in your editor and in `eslint` runs for JavaScript / TypeScript projects, use the plugin in [eslint-plugin/](eslint-plugin/). It ships a prebuilt binary for the common platforms, so it doesn't need Rust. See [eslint-plugin/README.md](eslint-plugin/README.md) for setup and options.

## Development

```sh
cargo build            # debug build
cargo test             # run the tests
cargo run -- src       # analyze this repo's own source
```

Code layout:

- `src/main.rs`: entry point, only starts the CLI
- `src/cli/`: command-line options, running the analysis and printing or saving the results
- `src/scanner/`: walking directories while respecting `.gitignore`
- `src/analyze/`: reading, parsing and resolving files in parallel (one thread per folder) and building the import graph
- `src/lang/`: one module per language for parsing imports/exports and resolving them to files
- `src/cycles/`: finding cycles in the import graph

Each feature lives in its own folder with a `mod.rs`; `src/` itself holds only `main.rs`.
