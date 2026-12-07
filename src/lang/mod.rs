//! Per-language parsing. Every language module exposes the same three functions:
//!
//! - `strip_comments(source) -> String`: removes comments (and, where needed, string
//!   contents) so the regexes below don't match commented-out or quoted code
//! - `find_imports(code) -> Vec<String>`: module specifiers the file depends on
//! - `find_exports(code) -> Vec<String>`: names the file makes available
//! - `resolve(import, from, project) -> Option<PathBuf>`: the project file an import
//!   points to, or `None` for external packages and unresolvable imports
//!
//! `find_imports` and `find_exports` receive the output of `strip_comments`.

/// Declares a lazily compiled regex for a `static`.
macro_rules! re {
    ($pattern:expr) => {
        std::sync::LazyLock::new(|| regex::Regex::new($pattern).unwrap())
    };
}

mod js;
mod python;
mod rust;
mod scanner;
mod vue;

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    JavaScript,
    TypeScript,
    Python,
    Rust,
    Vue,
}

impl Language {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()? {
            "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
            "ts" | "tsx" | "mts" | "cts" => Some(Self::TypeScript),
            "py" => Some(Self::Python),
            "rs" => Some(Self::Rust),
            "vue" => Some(Self::Vue),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Python => "Python",
            Self::Rust => "Rust",
            Self::Vue => "Vue",
        }
    }

    pub fn parse(self, source: &str) -> ParsedModule {
        let (strip_comments, find_imports, find_exports): (
            fn(&str) -> String,
            fn(&str) -> Vec<String>,
            fn(&str) -> Vec<String>,
        ) = match self {
            Self::JavaScript | Self::TypeScript => {
                (js::strip_comments, js::find_imports, js::find_exports)
            }
            Self::Python => (python::strip_comments, python::find_imports, python::find_exports),
            Self::Rust => (rust::strip_comments, rust::find_imports, rust::find_exports),
            Self::Vue => (vue::strip_comments, vue::find_imports, vue::find_exports),
        };

        let code = strip_comments(source);
        ParsedModule {
            imports: find_imports(&code),
            exports: find_exports(&code),
        }
    }

    /// The project file `import` (as found in `from`) points to, if it's part of the project.
    pub fn resolve(self, import: &str, from: &Path, project: &Project) -> Option<PathBuf> {
        let resolved = match self {
            Self::JavaScript | Self::TypeScript => js::resolve(import, from, project),
            Self::Python => python::resolve(import, from, project),
            Self::Rust => rust::resolve(import, from, project),
            Self::Vue => vue::resolve(import, from, project),
        }?;
        // A file importing itself (e.g. Rust `use self::Item`) is not a dependency.
        (resolved != from).then_some(resolved)
    }
}

/// What import resolution needs to know about the project being analyzed.
pub struct Project {
    /// Absolute, normalized project root.
    pub root: PathBuf,
    /// Every file found under the root (absolute paths). Imports only resolve to these.
    pub files: HashSet<PathBuf>,
    /// `paths` and `baseUrl` from `tsconfig.json` / `jsconfig.json`.
    pub ts_config: js::TsConfig,
}

impl Project {
    pub fn new(root: PathBuf, files: HashSet<PathBuf>) -> Self {
        let ts_config = js::TsConfig::load(&root);
        Self { root, files, ts_config }
    }

    fn has(&self, path: &Path) -> bool {
        self.files.contains(path)
    }
}

/// Resolves `.` and `..` without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// What a single source file depends on and what it exposes.
#[derive(Debug, Default)]
pub struct ParsedModule {
    /// Module specifiers as written in the source (e.g. `./utils`, `os.path`, `crate::lang`).
    pub imports: Vec<String>,
    /// Names the file makes available to other files.
    pub exports: Vec<String>,
}

/// Removes empty entries and duplicates, keeping first-seen order.
fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !item.is_empty() && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}
