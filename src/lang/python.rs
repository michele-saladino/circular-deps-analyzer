//! Python.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::scanner::{Contents, Escapes, Lines, Scanner};
use super::{Project, unique};

/// `import a, b.c as d`
static IMPORT: LazyLock<Regex> = re!(r"(?m)^[ \t]*import[ \t]+([^\n#]+)");
/// `from a.b import c`, `from . import x`, `from ..pkg import y`, `from . import (a, b)`
static FROM_IMPORT: LazyLock<Regex> =
    re!(r"(?m)^[ \t]*from[ \t]+(\.*[\w.]*)[ \t]+import[ \t]+(\([^)]*\)|[^\n]*)");

/// `__all__ = ["a", "b"]`
static ALL: LazyLock<Regex> = re!(r"(?ms)^__all__\s*(?::[^=]*)?=\s*[\[(](.*?)[\])]");
static QUOTED: LazyLock<Regex> = re!(r#"['"](\w+)['"]"#);
/// Top-level `def f`, `async def f`, `class C`
static TOP_DEF: LazyLock<Regex> = re!(r"(?m)^(?:async[ \t]+)?(?:def|class)[ \t]+(\w+)");
/// Top-level `NAME = ...` or `NAME: type = ...`
static TOP_ASSIGN: LazyLock<Regex> = re!(r"(?m)^([A-Za-z_]\w*)[ \t]*(?::[^=\n]*)?=[^=]");

/// Removes `#` comments and blanks triple-quoted strings (docstrings), so an `import`
/// written in a docstring isn't picked up. Single-line strings are kept because
/// `__all__` lists its names as strings.
pub fn strip_comments(source: &str) -> String {
    let mut s = Scanner::new(source);
    while let Some(c) = s.peek(0) {
        let triple = s.peek(1) == Some(c) && s.peek(2) == Some(c);
        match c {
            '#' => s.skip_line_comment(),
            '"' | '\'' if triple => s.string(3, &[c; 3], Escapes::Yes, Lines::Multi, Contents::Blank),
            '"' | '\'' => s.string(1, &[c], Escapes::Yes, Lines::Single, Contents::Keep),
            _ => s.copy(1),
        }
    }
    s.finish()
}

pub fn find_imports(code: &str) -> Vec<String> {
    let mut imports = Vec::new();
    for caps in IMPORT.captures_iter(code) {
        // `import a, b as c` -> `a`, `b`
        for part in caps[1].split(',') {
            if let Some(name) = part.split_whitespace().next() {
                imports.push(name.to_string());
            }
        }
    }
    for caps in FROM_IMPORT.captures_iter(code) {
        // `from X import a, b` -> `X.a`, `X.b`: each name may be a submodule.
        // If it's not (a class, a function), `resolve` falls back to `X`.
        let module = &caps[1];
        let separator = if module.ends_with('.') { "" } else { "." };
        let names = caps[2].trim_matches(|c: char| c == '(' || c == ')' || c.is_whitespace());
        for name in names.split(',') {
            match name.split_whitespace().next() {
                Some("*") | None => imports.push(module.to_string()),
                Some(name) => imports.push(format!("{module}{separator}{name}")),
            }
        }
    }
    unique(imports)
}

/// Resolves `a.b` to `a/b.py` or `a/b/__init__.py`, looking in the project root and `src/`.
/// Relative imports (`.a`, `..pkg.mod`) start from the importing file's package.
/// If the last segment isn't a module (`from a import SomeClass` → `a.SomeClass`),
/// falls back to the module that contains it.
pub fn resolve(import: &str, from: &Path, project: &Project) -> Option<PathBuf> {
    resolve_module(import, from, project).or_else(|| {
        let (parent, _) = import.rsplit_once('.')?;
        let parent = if parent.is_empty() { "." } else { parent };
        resolve_module(parent, from, project)
    })
}

fn resolve_module(import: &str, from: &Path, project: &Project) -> Option<PathBuf> {
    let dots = import.chars().take_while(|&c| c == '.').count();
    let module_path: PathBuf = import[dots..].split('.').filter(|s| !s.is_empty()).collect();

    let bases: Vec<PathBuf> = if dots > 0 {
        // `.` is the current package, each extra dot goes one package up.
        let mut base = from.parent()?.to_path_buf();
        for _ in 1..dots {
            base = base.parent()?.to_path_buf();
        }
        vec![base]
    } else {
        vec![project.root.clone(), project.root.join("src")]
    };

    bases.iter().find_map(|base| {
        let path = base.join(&module_path);
        let as_file = path.with_extension("py");
        let as_package = path.join("__init__.py");
        let empty = module_path.as_os_str().is_empty();
        [(!empty).then_some(as_file), Some(as_package)]
            .into_iter()
            .flatten()
            .find(|candidate| project.has(candidate))
    })
}

/// `__all__` is the explicit public API; otherwise falls back to public top-level names.
pub fn find_exports(code: &str) -> Vec<String> {
    if let Some(caps) = ALL.captures(code) {
        return unique(QUOTED.captures_iter(&caps[1]).map(|name| name[1].to_string()));
    }
    let defs = TOP_DEF.captures_iter(code);
    let assigns = TOP_ASSIGN.captures_iter(code);
    unique(
        defs.chain(assigns)
            .map(|caps| caps[1].to_string())
            .filter(|name| !name.starts_with('_')),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_comments_and_docstrings() {
        let src = "\"\"\"\nimport fake\n\"\"\"\nx = '#' # comment\n";
        assert_eq!(strip_comments(src), "\"\"\"\n\n\"\"\"\nx = '#' \n");
    }

    #[test]
    fn finds_imports_and_exports() {
        let src = r#"
import os, sys as system
from collections import OrderedDict
from . import sibling
from ..pkg.mod import thing
# import commented

VERSION = "1.0"
_private = 1

def public(): pass
def _hidden(): pass
class Model:
    inner = 1
"#;
        let code = strip_comments(src);
        assert_eq!(
            find_imports(&code),
            ["os", "sys", "collections.OrderedDict", ".sibling", "..pkg.mod.thing"]
        );
        assert_eq!(find_exports(&code), ["public", "Model", "VERSION"]);
    }

    #[test]
    fn prefers_dunder_all() {
        let src = "__all__ = ['a', \"b\"]\ndef a(): pass\ndef c(): pass\n\"\"\"\nimport in_docstring\n\"\"\"\n";
        let code = strip_comments(src);
        assert!(find_imports(&code).is_empty());
        assert_eq!(find_exports(&code), ["a", "b"]);
    }
}
