//! Reads, parses and resolves the selected files, one thread per folder.
//!
//! The files are arranged into their folder tree. Each folder spawns a thread per
//! subfolder, analyzes its own files meanwhile, then waits for its subfolders and
//! merges their results into its own map, which it hands back to its parent.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, Scope, ScopedJoinHandle};

use crate::cycles;
use crate::lang::{Language, ParsedModule, Project};

pub struct SourceFile {
    pub language: Language,
    pub module: ParsedModule,
    /// For each of `module.imports`, in the same order: the project file it points to.
    pub targets: Vec<Option<PathBuf>>,
}

/// Each analyzed file mapped to what it imports and exports, sorted by path.
pub type Sources = BTreeMap<PathBuf, SourceFile>;

/// Files whose language is not supported, or that can't be read, are left out.
pub fn analyze(files: &[PathBuf], project: &Project) -> Sources {
    // Parents wait for their subfolders, so the live threads are capped to keep huge
    // trees from spawning thousands of them. Past the cap, subfolders run inline.
    let cores = thread::available_parallelism().map_or(4, |n| n.get());
    analyze_with_threads(files, project, cores * 4)
}

/// [`analyze`] with at most `max_threads` extra threads alive at once.
fn analyze_with_threads(files: &[PathBuf], project: &Project, max_threads: usize) -> Sources {
    let mut tree = Folder::default();
    for file in files.iter().filter(|f| Language::from_path(f).is_some()) {
        tree.insert(file);
    }
    tree.analyze(project, &ThreadBudget(AtomicUsize::new(max_threads)))
}

/// Each analyzed file mapped to the imports that resolve to other analyzed files.
/// When several imports point to the same file, the first one is kept.
pub fn graph(sources: &Sources) -> cycles::Graph {
    sources
        .iter()
        .map(|(path, file)| {
            let mut imports: Vec<cycles::Import> = Vec::new();
            for (specifier, target) in file.module.imports.iter().zip(&file.targets) {
                let Some(target) = target.as_ref().filter(|t| sources.contains_key(*t)) else {
                    continue;
                };
                if !imports.iter().any(|i| &i.target == target) {
                    imports.push(cycles::Import {
                        target: target.clone(),
                        specifier: specifier.clone(),
                    });
                }
            }
            (path.clone(), imports)
        })
        .collect()
}

#[derive(Default)]
struct Folder<'a> {
    files: Vec<&'a Path>,
    subfolders: BTreeMap<&'a OsStr, Folder<'a>>,
}

impl<'a> Folder<'a> {
    fn insert(&mut self, file: &'a Path) {
        let mut folder = self;
        for component in file.parent().into_iter().flat_map(Path::components) {
            folder = folder.subfolders.entry(component.as_os_str()).or_default();
        }
        folder.files.push(file);
    }

    fn analyze(&self, project: &Project, threads: &ThreadBudget) -> Sources {
        thread::scope(|scope| {
            // The last subfolder runs on this thread rather than leaving it idle, which
            // also keeps chains of single folders (`/`, `/Users`, ...) from spawning.
            let last = self.subfolders.len().saturating_sub(1);
            let mut spawned = Vec::new();
            let mut inline = Vec::new();
            for (i, sub) in self.subfolders.values().enumerate() {
                let handle = (i < last)
                    .then(|| threads.spawn(scope, || sub.analyze(project, threads)))
                    .flatten();
                match handle {
                    Some(handle) => spawned.push(handle),
                    None => inline.push(sub),
                }
            }

            let mut sources: Sources = self
                .files
                .iter()
                .filter_map(|file| analyze_file(file, project))
                .collect();
            for sub in inline {
                sources.append(&mut sub.analyze(project, threads));
            }
            for handle in spawned {
                let mut sub_sources = handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                sources.append(&mut sub_sources);
            }
            sources
        })
    }
}

/// How many more threads may be started.
struct ThreadBudget(AtomicUsize);

impl ThreadBudget {
    /// Runs `work` on a new thread, or returns `None` when the budget is used up.
    fn spawn<'scope, T: Send + 'scope>(
        &'scope self,
        scope: &'scope Scope<'scope, '_>,
        work: impl FnOnce() -> T + Send + 'scope,
    ) -> Option<ScopedJoinHandle<'scope, T>> {
        self.0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
            .ok()?;
        Some(scope.spawn(move || {
            let result = work();
            self.0.fetch_add(1, Ordering::AcqRel);
            result
        }))
    }
}

fn analyze_file(path: &Path, project: &Project) -> Option<(PathBuf, SourceFile)> {
    let language = Language::from_path(path)?;
    let source = fs::read_to_string(path)
        .map_err(|err| eprintln!("warning: could not read {}: {err}", path.display()))
        .ok()?;
    let module = language.parse(&source);
    let targets = module
        .imports
        .iter()
        .map(|import| language.resolve(import, path, project))
        .collect();
    Some((
        path.to_path_buf(),
        SourceFile {
            language,
            module,
            targets,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder of files, deleted when dropped.
    struct TempTree(PathBuf);

    impl TempTree {
        /// `files` are `(relative path, contents)` pairs. `name` must be unique per test.
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let root =
                std::env::temp_dir().join(format!("cda-analyze-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for (path, contents) in files {
                let path = root.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, contents).unwrap();
            }
            Self(root)
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.join(relative)
        }

        fn paths(&self, relative: &[&str]) -> Vec<PathBuf> {
            relative.iter().map(|r| self.path(r)).collect()
        }

        fn project(&self, files: &[PathBuf]) -> Project {
            Project::new(self.0.clone(), files.iter().cloned().collect())
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn keys(sources: &Sources) -> Vec<PathBuf> {
        sources.keys().cloned().collect()
    }

    /// Every file imports the next one in the list, which spans many folders.
    fn chain(depth: usize, width: usize) -> Vec<(String, String)> {
        let mut files = Vec::new();
        for d in 0..depth {
            for w in 0..width {
                files.push(format!("{}w{w}/f.js", "d/".repeat(d)));
            }
        }
        let mut out: Vec<(String, String)> = Vec::new();
        for (i, file) in files.iter().enumerate() {
            let next = &files[(i + 1) % files.len()];
            let up = "../".repeat(file.matches('/').count());
            out.push((file.clone(), format!("import './{up}{next}';\n")));
        }
        out
    }

    #[test]
    fn folder_tree_groups_files_by_folder() {
        let files = [
            PathBuf::from("/r/a.js"),
            PathBuf::from("/r/x/b.js"),
            PathBuf::from("/r/x/c.js"),
            PathBuf::from("/r/x/y/d.js"),
        ];
        let mut tree = Folder::default();
        for file in &files {
            tree.insert(file);
        }
        let r = &tree.subfolders[OsStr::new("/")].subfolders[OsStr::new("r")];
        assert_eq!(r.files, [files[0].as_path()]);
        let x = &r.subfolders[OsStr::new("x")];
        assert_eq!(x.files, [files[1].as_path(), files[2].as_path()]);
        assert_eq!(x.subfolders[OsStr::new("y")].files, [files[3].as_path()]);
        assert!(tree.files.is_empty());
    }

    #[test]
    fn analyzes_files_in_every_folder() {
        let tree = TempTree::new(
            "every-folder",
            &[
                ("a.js", "import './x/b.js';\nexport const a = 1;\n"),
                ("x/b.js", "import '../a';\nimport 'react';\n"),
                ("x/y/c.ts", "export default 1;\n"),
                ("z/d.py", "import os\n"),
            ],
        );
        let files = tree.paths(&["a.js", "x/b.js", "x/y/c.ts", "z/d.py"]);
        let sources = analyze(&files, &tree.project(&files));

        assert_eq!(keys(&sources), files);
        let a = &sources[&files[0]];
        assert_eq!(a.language, Language::JavaScript);
        assert_eq!(a.module.imports, ["./x/b.js"]);
        assert_eq!(a.module.exports, ["a"]);
        assert_eq!(a.targets, [Some(files[1].clone())]);
        // Resolution across folders, and external packages left unresolved.
        assert_eq!(sources[&files[1]].module.imports, ["../a", "react"]);
        assert_eq!(sources[&files[1]].targets, [Some(files[0].clone()), None]);
        assert_eq!(sources[&files[2]].language, Language::TypeScript);
        assert_eq!(sources[&files[3]].language, Language::Python);
    }

    #[test]
    fn targets_line_up_with_imports() {
        let tree = TempTree::new(
            "targets",
            &[
                (
                    "a.js",
                    "import 'lodash';\nimport './b';\nimport './missing';\n",
                ),
                ("b.js", ""),
            ],
        );
        let files = tree.paths(&["a.js", "b.js"]);
        let sources = analyze(&files, &tree.project(&files));
        let a = &sources[&files[0]];
        assert_eq!(a.module.imports.len(), a.targets.len());
        assert_eq!(a.targets, [None, Some(files[1].clone()), None]);
    }

    #[test]
    fn skips_unsupported_and_unreadable_files() {
        let tree = TempTree::new(
            "skips",
            &[
                ("a.js", ""),
                ("notes.txt", "import './a'"),
                ("x/README.md", ""),
            ],
        );
        let mut files = tree.paths(&["a.js", "notes.txt", "x/README.md"]);
        files.push(tree.path("x/gone.js"));
        let sources = analyze(&files, &tree.project(&files));
        assert_eq!(keys(&sources), [tree.path("a.js")]);
    }

    #[test]
    fn no_files_gives_an_empty_map() {
        let project = Project::new(std::env::temp_dir(), Default::default());
        assert!(analyze(&[], &project).is_empty());
    }

    #[test]
    fn same_result_with_any_number_of_threads() {
        let files: Vec<(String, String)> = chain(5, 4);
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(p, c)| (p.as_str(), c.as_str()))
            .collect();
        let tree = TempTree::new("thread-counts", &refs);
        let paths: Vec<PathBuf> = files.iter().map(|(p, _)| tree.path(p)).collect();
        let project = tree.project(&paths);

        let summary = |sources: &Sources| -> Vec<(PathBuf, Vec<Option<PathBuf>>)> {
            sources
                .iter()
                .map(|(p, f)| (p.clone(), f.targets.clone()))
                .collect()
        };
        // 0 runs everything on the calling thread; 1 and 3 run out of threads partway.
        let expected = summary(&analyze_with_threads(&paths, &project, 0));
        assert_eq!(expected.len(), paths.len());
        for (i, (_, targets)) in expected.iter().enumerate() {
            let next = next_in_chain(&paths, &expected[i].0);
            assert_eq!(targets, &[Some(next)], "{}", expected[i].0.display());
        }
        for max_threads in [1, 3, 64] {
            let sources = analyze_with_threads(&paths, &project, max_threads);
            assert_eq!(summary(&sources), expected, "max_threads = {max_threads}");
        }
    }

    /// The file after `file` in the import chain built by [`chain`].
    fn next_in_chain(chain_order: &[PathBuf], file: &Path) -> PathBuf {
        let i = chain_order.iter().position(|p| p == file).unwrap();
        chain_order[(i + 1) % chain_order.len()].clone()
    }

    #[test]
    fn returns_every_thread_to_the_budget() {
        let files: Vec<(String, String)> = chain(3, 6);
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(p, c)| (p.as_str(), c.as_str()))
            .collect();
        let tree = TempTree::new("budget", &refs);
        let paths: Vec<PathBuf> = files.iter().map(|(p, _)| tree.path(p)).collect();
        let project = tree.project(&paths);

        let mut folders = Folder::default();
        for path in &paths {
            folders.insert(path);
        }
        let budget = ThreadBudget(AtomicUsize::new(4));
        assert_eq!(folders.analyze(&project, &budget).len(), paths.len());
        assert_eq!(budget.0.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn budget_refuses_threads_once_used_up() {
        let budget = ThreadBudget(AtomicUsize::new(1));
        thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let first = budget.spawn(scope, move || rx.recv().unwrap());
            assert!(first.is_some());
            assert!(budget.spawn(scope, || ()).is_none());
            tx.send(()).unwrap();
            first.unwrap().join().unwrap();
        });
        assert_eq!(budget.0.load(Ordering::SeqCst), 1);
    }
}
