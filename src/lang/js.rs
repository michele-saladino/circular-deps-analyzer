//! JavaScript / TypeScript (ES modules and CommonJS).

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::scanner::{Contents, Escapes, Lines, Scanner};
use super::{Project, normalize, unique};

/// `import x from 'a'`, `import 'a'`, `import type {X} from 'a'`, `export {x} from 'a'`, `export * from 'a'`
static STATIC_IMPORT: LazyLock<Regex> =
    re!(r#"(?m)^\s*(?:import|export)\s+(?:type\s+)?(?:[^'";]*?\s+from\s+)?['"]([^'"]+)['"]"#);
/// `require('a')`, `import('a')`, TypeScript's `import x = require('a')` and `import('a').Type`
static DYNAMIC_IMPORT: LazyLock<Regex> =
    re!(r#"\b(?:require|import)\s*\(\s*['"]([^'"]+)['"]\s*\)"#);

/// `export const x`, `export function f`, `export class C`, `export interface I`, ...
static EXPORT_DECL: LazyLock<Regex> = re!(
    r"(?m)^\s*export\s+(?:declare\s+)?(?:async\s+)?(?:abstract\s+)?(?:const\s+enum|const|let|var|function\s*\*?|class|interface|type|enum|namespace)\s+([A-Za-z_$][\w$]*)"
);
/// `export default ...` and TypeScript's `export = ...`
static EXPORT_DEFAULT: LazyLock<Regex> = re!(r"(?m)^\s*export\s+(?:default\b|=)");
/// `export { a, b as c }` and `export type { T }`
static EXPORT_LIST: LazyLock<Regex> = re!(r"(?m)^\s*export\s+(?:type\s+)?\{([^}]*)\}");
/// `export * from 'a'`, `export * as ns from 'a'`
static EXPORT_STAR: LazyLock<Regex> =
    re!(r"(?m)^\s*export\s+\*\s*(?:as\s+([A-Za-z_$][\w$]*)\s+)?from\b");
static CJS_DEFAULT: LazyLock<Regex> = re!(r"\bmodule\.exports\s*=");
static CJS_NAMED: LazyLock<Regex> = re!(r"\b(?:module\.)?exports\.([A-Za-z_$][\w$]*)\s*=");

/// Removes `//` and `/* */` comments. String contents are kept because import paths are strings.
pub fn strip_comments(source: &str) -> String {
    let mut s = Scanner::new(source);
    while let Some(c) = s.peek(0) {
        match (c, s.peek(1)) {
            ('/', Some('/')) => s.skip_line_comment(),
            ('/', Some('*')) => s.skip_block_comment(),
            ('"' | '\'', _) => s.string(1, &[c], Escapes::Yes, Lines::Single, Contents::Keep),
            ('`', _) => s.string(1, &['`'], Escapes::Yes, Lines::Multi, Contents::Keep),
            _ => s.copy(1),
        }
    }
    s.finish()
}

pub fn find_imports(code: &str) -> Vec<String> {
    let static_imports = STATIC_IMPORT.captures_iter(code);
    let dynamic_imports = DYNAMIC_IMPORT.captures_iter(code);
    unique(static_imports.chain(dynamic_imports).map(|caps| caps[1].to_string()))
}

pub fn find_exports(code: &str) -> Vec<String> {
    let mut exports = Vec::new();

    for caps in EXPORT_DECL.captures_iter(code) {
        exports.push(caps[1].to_string());
    }
    if EXPORT_DEFAULT.is_match(code) || CJS_DEFAULT.is_match(code) {
        exports.push("default".to_string());
    }
    for caps in EXPORT_LIST.captures_iter(code) {
        for name in caps[1].split(',') {
            // `type T`, `a as b`, `a as default`
            let name = name.trim().trim_start_matches("type ").trim();
            let exported = name.rsplit(" as ").next().unwrap_or(name).trim();
            exports.push(exported.to_string());
        }
    }
    for caps in EXPORT_STAR.captures_iter(code) {
        exports.push(caps.get(1).map_or("*", |m| m.as_str()).to_string());
    }
    for caps in CJS_NAMED.captures_iter(code) {
        exports.push(caps[1].to_string());
    }

    unique(exports)
}

/// Extensions tried for extensionless imports, in priority order.
const EXTENSIONS: [&str; 9] = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "vue"];

/// Resolves relative imports (`./a`, `../b`), tsconfig `paths` aliases, `baseUrl` imports
/// and the `@/` → `src/` convention. Bare package names (`react`) resolve to `None`.
pub fn resolve(import: &str, from: &Path, project: &Project) -> Option<PathBuf> {
    let is_relative = import == "." || import == ".." || import.starts_with("./") || import.starts_with("../");
    let bases: Vec<PathBuf> = if is_relative {
        vec![from.parent()?.join(import)]
    } else {
        let mut bases = project.ts_config.alias_targets(import);
        if let Some(base_url) = &project.ts_config.base_url {
            bases.push(base_url.join(import));
        }
        if let Some(rest) = import.strip_prefix("@/") {
            bases.push(project.root.join("src").join(rest));
        }
        bases
    };
    bases.iter().find_map(|base| with_extensions(&normalize(base), project))
}

/// Finds the file an import path refers to: exact match, added extension,
/// `.js` written for a `.ts` file, or a directory `index` file.
fn with_extensions(base: &Path, project: &Project) -> Option<PathBuf> {
    if project.has(base) {
        return Some(base.to_path_buf());
    }
    let with_ext = |path: &Path, ext: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(ext);
        PathBuf::from(name)
    };
    let ts_for_js = match base.extension().and_then(|e| e.to_str()) {
        Some("js") => Some("ts"),
        Some("jsx") => Some("tsx"),
        Some("mjs") => Some("mts"),
        Some("cjs") => Some("cts"),
        _ => None,
    };
    let candidates = EXTENSIONS
        .iter()
        .map(|ext| with_ext(base, ext))
        .chain(ts_for_js.map(|ext| base.with_extension(ext)))
        .chain(EXTENSIONS.iter().map(|ext| with_ext(&base.join("index"), ext)));
    candidates.into_iter().find(|candidate| project.has(candidate))
}

/// The parts of `tsconfig.json` (or `jsconfig.json`) that affect import resolution.
#[derive(Debug, Default)]
pub struct TsConfig {
    pub base_url: Option<PathBuf>,
    /// `paths` entries: pattern (e.g. `@/*`) and absolute target patterns (e.g. `/repo/src/*`).
    paths: Vec<(String, Vec<PathBuf>)>,
}

impl TsConfig {
    /// Reads `tsconfig.json` or `jsconfig.json` from the project root, if present.
    pub fn load(root: &Path) -> Self {
        static TRAILING_COMMA: LazyLock<Regex> = re!(r",(\s*[}\]])");

        for name in ["tsconfig.json", "jsconfig.json"] {
            let Ok(text) = std::fs::read_to_string(root.join(name)) else {
                continue;
            };
            // tsconfig allows comments and trailing commas; plain JSON doesn't.
            let json = TRAILING_COMMA.replace_all(&strip_comments(&text), "$1").into_owned();
            let Ok(config) = serde_json::from_str::<serde_json::Value>(&json) else {
                eprintln!("warning: could not parse {name}, ignoring path aliases");
                continue;
            };
            let options = &config["compilerOptions"];
            let base_url = options["baseUrl"].as_str().map(|b| normalize(&root.join(b)));
            let paths_base = base_url.clone().unwrap_or_else(|| root.to_path_buf());
            let paths = options["paths"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(pattern, targets)| {
                    let targets = targets
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|t| t.as_str())
                        .map(|t| normalize(&paths_base.join(t)))
                        .collect();
                    (pattern.clone(), targets)
                })
                .collect();
            return Self { base_url, paths };
        }
        Self::default()
    }

    /// Paths an aliased import could point to, e.g. `@/a/b` with `"@/*": ["src/*"]` → `/repo/src/a/b`.
    fn alias_targets(&self, import: &str) -> Vec<PathBuf> {
        let mut targets = Vec::new();
        for (pattern, pattern_targets) in &self.paths {
            let wildcard = match pattern.split_once('*') {
                Some((prefix, suffix)) => import
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.strip_suffix(suffix)),
                None => (import == pattern).then_some(""),
            };
            if let Some(wildcard) = wildcard {
                for target in pattern_targets {
                    targets.push(PathBuf::from(target.to_string_lossy().replace('*', wildcard)));
                }
            }
        }
        targets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_comments_but_keeps_urls_in_strings() {
        let src = "const u = 'http://x'; // gone\n/* also\ngone */ok";
        assert_eq!(strip_comments(src), "const u = 'http://x'; \n\n ok");
    }

    #[test]
    fn finds_imports() {
        let src = r#"
import React from 'react';
import { a,
  b } from "./multi";
import type { T } from './types';
import './side-effect.css';
// import { nope } from './commented';
export * from './reexport';
const fs = require('fs');
const lazy = await import('./lazy');
"#;
        assert_eq!(
            find_imports(&strip_comments(src)),
            ["react", "./multi", "./types", "./side-effect.css", "./reexport", "fs", "./lazy"]
        );
    }

    #[test]
    fn finds_exports() {
        let src = r#"
export const x = 1;
export async function load() {}
export default class App {}
export interface Props {}
export { a, b as c, type T };
export * as ns from './ns';
module.exports.helper = () => {};
"#;
        assert_eq!(
            find_exports(&strip_comments(src)),
            ["x", "load", "Props", "default", "a", "c", "T", "ns", "helper"]
        );
    }

    #[test]
    fn finds_typescript_specific_forms() {
        let src = r#"
import fs = require('fs');
type Cfg = import('./config').Config;
export declare const VERSION: string;
export const enum Mode { A }
export abstract class Base {}
export type { Props } from './props';
export = Base;
"#;
        let code = strip_comments(src);
        assert_eq!(find_imports(&code), ["./props", "fs", "./config"]);
        assert_eq!(find_exports(&code), ["VERSION", "Mode", "Base", "default", "Props"]);
    }
}
