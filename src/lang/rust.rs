//! Rust.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::scanner::{Contents, Escapes, Lines, Scanner};
use super::{Project, unique};

/// `use a::b;`, `pub use a::{b, c};`, `pub(crate) use ...;`
static USE: LazyLock<Regex> = re!(r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+([^;]+);");
/// Start of an inline module: `mod tests {`
static INLINE_MOD: LazyLock<Regex> =
    re!(r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+\w+[ \t]*\{");
/// Top-level public items: `pub fn`, `pub struct`, `pub const fn`, `pub static mut`, ...
/// Only unindented items count, so methods inside `impl` blocks are skipped.
/// Restricted visibility like `pub(crate)` is not an export.
static PUB_ITEM: LazyLock<Regex> = re!(
    r#"(?m)^pub\s+(?:(?:const|async|unsafe)\s+)*(?:extern\s+"[^"]*"\s+)?(?:fn|struct|enum|trait|type|const|static|mod|union)\s+(?:mut\s+)?(\w+)"#
);

/// Removes `//` and `/* */` comments and blanks string contents (including raw
/// `r#"..."#` strings), so code inside test fixtures or strings isn't picked up.
pub fn strip_comments(source: &str) -> String {
    let mut s = Scanner::new(source);
    while let Some(c) = s.peek(0) {
        if let Some(hashes) = raw_string_hashes(&s) {
            let close: Vec<char> =
                std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
            s.string(2 + hashes, &close, Escapes::No, Lines::Multi, Contents::Blank);
            continue;
        }
        match (c, s.peek(1)) {
            ('/', Some('/')) => s.skip_line_comment(),
            ('/', Some('*')) => s.skip_block_comment(),
            ('"', _) => s.string(1, &['"'], Escapes::Yes, Lines::Multi, Contents::Blank),
            // Copied verbatim so a `'"'` char literal doesn't open a string.
            ('\'', _) => s.copy(char_literal_len(&s)),
            _ => s.copy(1),
        }
    }
    s.finish()
}

/// Paths from `use` statements, with `use a::{b, c::d}` expanded to `a::b`, `a::c::d`.
///
/// `mod x;` declarations are not imports: they build the module tree, and a child
/// using `super::` items from its parent is normal Rust, not a circular dependency.
/// `use` inside inline modules (`mod tests { use super::*; }`) is skipped because
/// `super` there means the file itself.
pub fn find_imports(code: &str) -> Vec<String> {
    let code = remove_inline_modules(code);
    let uses = USE.captures_iter(&code).flat_map(|caps| {
        let tree = caps[1].split_whitespace().collect::<Vec<_>>().join(" ");
        expand_use_tree(&tree)
    });
    unique(uses)
}

pub fn find_exports(code: &str) -> Vec<String> {
    unique(PUB_ITEM.captures_iter(code).map(|caps| caps[1].to_string()))
}

/// Resolves a `use` path to the deepest module file it names:
/// `crate::lang::js::parse` → `src/lang/js.rs`. Paths into `std` or other crates → `None`.
pub fn resolve(import: &str, from: &Path, project: &Project) -> Option<PathBuf> {
    let root = crate_root(from, project)?;
    let mut segments = import.split("::").map(str::trim);
    let mut current = match segments.next()? {
        "crate" => root.clone(),
        "self" => from.to_path_buf(),
        "super" => parent_module(from, &root, project)?,
        name => child_module(from, name, &root, project)?,
    };
    for segment in segments {
        let next = match segment {
            "super" => parent_module(&current, &root, project),
            name => child_module(&current, name, &root, project),
        };
        match next {
            Some(module) => current = module,
            None => break, // the rest of the path is an item inside `current`
        }
    }
    Some(current)
}

/// `src/lib.rs` or `src/main.rs` of the crate containing `file`.
fn crate_root(file: &Path, project: &Project) -> Option<PathBuf> {
    let manifest_dir = file.ancestors().skip(1).find(|dir| dir.join("Cargo.toml").is_file())?;
    let src = manifest_dir.join("src");
    let roots = [src.join("lib.rs"), src.join("main.rs")];
    if roots.iter().any(|root| root == file) {
        return Some(file.to_path_buf());
    }
    roots.into_iter().find(|root| project.has(root))
}

/// Directory holding the child modules of `module`:
/// `src/main.rs` → `src/`, `src/lang.rs` → `src/lang/`, `src/lang/mod.rs` → `src/lang/`.
fn module_dir(module: &Path, root: &Path) -> Option<PathBuf> {
    if module == root || module.file_name()? == "mod.rs" {
        Some(module.parent()?.to_path_buf())
    } else {
        Some(module.with_extension(""))
    }
}

fn child_module(module: &Path, name: &str, root: &Path, project: &Project) -> Option<PathBuf> {
    let dir = module_dir(module, root)?;
    [dir.join(format!("{name}.rs")), dir.join(name).join("mod.rs")]
        .into_iter()
        .find(|candidate| project.has(candidate))
}

fn parent_module(module: &Path, root: &Path, project: &Project) -> Option<PathBuf> {
    if module == root {
        return None;
    }
    let container = if module.file_name()? == "mod.rs" {
        module.parent()?.parent()?
    } else {
        module.parent()?
    };
    if container == root.parent()? {
        return Some(root.to_path_buf());
    }
    [container.with_extension("rs"), container.join("mod.rs")]
        .into_iter()
        .find(|candidate| project.has(candidate))
}

/// `a::{b, c::{d, self}, e as f}` → `a::b`, `a::c::d`, `a::c`, `a::e`
fn expand_use_tree(tree: &str) -> Vec<String> {
    let tree = tree.trim();
    let Some(open) = tree.find('{') else {
        let path = tree.split(" as ").next().unwrap_or(tree).trim();
        return vec![path.to_string()];
    };
    let close = tree.rfind('}').unwrap_or(tree.len());
    let prefix = &tree[..open];
    split_top_level(&tree[open + 1..close])
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .flat_map(expand_use_tree)
        .map(|sub| match sub.as_str() {
            "self" => prefix.trim_end_matches("::").to_string(),
            _ => format!("{prefix}{sub}"),
        })
        .collect()
}

/// Splits on commas that aren't inside nested braces.
fn split_top_level(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Drops the bodies of inline `mod name { ... }` blocks.
/// Relies on strings being blanked by `strip_comments`, so braces can be counted.
fn remove_inline_modules(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(start) = INLINE_MOD.find(rest) {
        out.push_str(&rest[..start.start()]);
        let body = &rest[start.end()..];
        let mut depth = 1;
        let mut end = body.len();
        for (i, c) in body.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &body[end..];
    }
    out.push_str(rest);
    out
}

/// If a raw string (`r"`, `r#"`, `br"`, ...) starts here, returns its number of `#`.
fn raw_string_hashes(s: &Scanner) -> Option<usize> {
    let is_ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let prefix_ok = !is_ident(s.prev(1)) || (s.prev(1) == Some('b') && !is_ident(s.prev(2)));
    if s.peek(0) != Some('r') || !prefix_ok {
        return None;
    }
    let hashes = (1..).take_while(|&k| s.peek(k) == Some('#')).count();
    (s.peek(1 + hashes) == Some('"')).then_some(hashes)
}

/// Length of a char literal starting at a `'` (`'a'`, `'\n'`, `'\u{1F600}'`), or 1 for a lifetime.
fn char_literal_len(s: &Scanner) -> usize {
    if s.peek(1) == Some('\\') {
        (2..)
            .take_while(|&k| s.peek(k).is_some())
            .find(|&k| s.peek(k) == Some('\''))
            .map_or(1, |k| k + 1)
    } else if s.peek(2) == Some('\'') {
        3
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_comments_and_strings() {
        let src = "let a = '\"'; let s = r#\"use x;\"#; let t = \"// no\"; fn f<'a>() {} // c";
        assert_eq!(
            strip_comments(src),
            "let a = '\"'; let s = r#\"\"#; let t = \"\"; fn f<'a>() {} "
        );
    }

    #[test]
    fn finds_imports_and_exports() {
        let src = r#"
mod lang;
pub mod scan;
use std::path::{
    Path, PathBuf,
};
pub use crate::lang::Language;
// use commented::out;

pub struct Config;
pub const fn make() {}
pub const LIMIT: usize = 3;
pub(crate) fn internal() {}
fn private() {}
impl Config {
    pub fn method() {}
}
const FIXTURE: &str = "\nuse fake::import;\n";
use crate::a::{b, c::{d, self}, e as f};
#[cfg(test)]
mod tests {
    use super::*;
    fn nested() { if true {} }
}
"#;
        let code = strip_comments(src);
        assert_eq!(
            find_imports(&code),
            [
                "std::path::Path",
                "std::path::PathBuf",
                "crate::lang::Language",
                "crate::a::b",
                "crate::a::c::d",
                "crate::a::c",
                "crate::a::e",
            ]
        );
        assert_eq!(find_exports(&code), ["scan", "Config", "make", "LIMIT"]);
    }
}
