//! Finds the files to analyze.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

/// Directories that are always skipped, even when not listed in `.gitignore`.
const ALWAYS_IGNORED: [&str; 2] = ["node_modules", "target"];

/// Returns every file under `root` that is not ignored, sorted by path.
///
/// Ignored means: matched by `.gitignore` / `.ignore` files, hidden (dotfiles and
/// dot-directories), or inside one of [`ALWAYS_IGNORED`]. Entries that can't be read
/// are reported as warnings on stderr and skipped.
pub fn scan(root: &Path) -> Vec<PathBuf> {
    let walker = WalkBuilder::new(root)
        .filter_entry(|entry| {
            !entry
                .file_name()
                .to_str()
                .is_some_and(|name| ALWAYS_IGNORED.contains(&name))
        })
        .build();

    let mut files: Vec<PathBuf> = walker
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(err) => {
                eprintln!("warning: {err}");
                None
            }
        })
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .map(|entry| entry.into_path())
        .collect();
    files.sort();
    files
}
