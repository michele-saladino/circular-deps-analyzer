# @michele-saladino/eslint-plugin-circular-deps

An ESLint rule that reports imports creating a circular dependency between project files. The analysis is done by the `circular-deps-analyzer` Rust binary in the parent folder, which the plugin runs once per lint run and caches.

## Install

The package is published to GitHub Packages, which needs a token to install even though the package is public. Point the `@michele-saladino` scope at it in your project's `.npmrc`:

```ini
@michele-saladino:registry=https://npm.pkg.github.com
//npm.pkg.github.com/:_authToken=${GITHUB_PACKAGES_TOKEN}
```

Set `GITHUB_PACKAGES_TOKEN` to a token with the `read:packages` scope. With the GitHub CLI: `gh auth refresh -h github.com -s read:packages`, then `export GITHUB_PACKAGES_TOKEN="$(gh auth token)"`. In GitHub Actions, use `${{ secrets.GITHUB_TOKEN }}` with `permissions: packages: read`, after giving the repository read access in the package's settings.

```sh
npm install -D @michele-saladino/eslint-plugin-circular-deps
```

## Setup (ESLint 9, flat config)

```js
// eslint.config.js
import circularDeps from "@michele-saladino/eslint-plugin-circular-deps";

export default [
  circularDeps.configs.recommended,
];
```

In a CommonJS config (`eslint.config.cjs`), use `require("@michele-saladino/eslint-plugin-circular-deps").default`. This needs Node 20.19+ or 22.12+, which can `require()` ES modules.

Or configure the rule yourself:

```js
import circularDeps from "@michele-saladino/eslint-plugin-circular-deps";

export default [
  {
    plugins: { "circular-deps": circularDeps },
    rules: {
      "circular-deps/no-cycle": ["error", { root: "src" }],
    },
  },
];
```

Each import that closes a loop is reported on its specifier:

```
src/a.js
  1:19  error  Import of './sub/b' creates a circular dependency: src/a.js → src/sub/b.js → src/sub/c.js → src/a.js
```

## Options

| Option       | Default                    | Meaning |
|--------------|----------------------------|---------|
| `root`       | ESLint's working directory | Folder to analyze, relative to the working directory. Files outside it are not checked. |
| `binaryPath` | bundled binary             | Path to a `circular-deps-analyzer` binary to use instead. |
| `cacheMs`    | `5000`                     | How long an analysis is reused. One lint run analyzes the project once; in an editor, results can be up to this old. |

The `CIRCULAR_DEPS_ANALYZER_BIN` environment variable also overrides the binary.

The analyzer respects `.gitignore`, so keep `node_modules` ignored.

## Platforms and releases

The package ships a prebuilt analyzer for darwin-arm64, darwin-x64, linux-arm64, linux-x64 (static musl, also Alpine) and win32-x64, in `bin/<platform>-<arch>/`. Installing it does not need Rust. On other platforms, build `circular-deps-analyzer` yourself and point `binaryPath` or `CIRCULAR_DEPS_ANALYZER_BIN` at it.

The binaries are built by `.github/workflows/release.yml`. To release:

1. Bump `version` in `package.json`.
2. Push a matching tag: `git tag v0.2.0 && git push origin v0.2.0`.

The workflow builds and tests the Linux and Windows binaries on their own runners and cross-compiles both macOS binaries on Linux with `cargo-zigbuild` (not tested in CI), then publishes one package with all binaries to GitHub Packages, using the workflow's built-in `GITHUB_TOKEN`. Starting the workflow by hand builds and tests without publishing.

`npm publish` refuses to run when a platform's binary is missing (`prepublishOnly`), so a local publish cannot ship a partial package.

## Development

The plugin is written in TypeScript (`src/`) and published as ESM with type declarations (`dist/`). The scripts and tests are `.ts` files that Node 24 runs directly.

```sh
npm install
npm run build:binary   # build the analyzer for this machine (requires Rust)
npm run typecheck      # type-check src, scripts and tests
npm test
npm run build          # compile src/ to dist/ (also runs on npm pack / publish)
```
