//! Everything the CLI prints or saves.

use std::fs;
use std::path::{Path, PathBuf};

use crate::analyze::Sources;
use crate::lang::Language;

use super::report::{CycleReport, relative};

/// Missing parent folders of `path` are created.
pub fn save_json(reports: &[CycleReport], path: &Path) -> std::io::Result<()> {
    let text = reports_json(reports);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text + "\n")
}

/// `[{ files, reason, loops: [[{ from, to, specifier }]] }]`, pretty-printed.
pub fn reports_json(reports: &[CycleReport]) -> String {
    let json: Vec<serde_json::Value> = reports
        .iter()
        .map(|r| {
            let loops: Vec<Vec<serde_json::Value>> = r
                .loops
                .iter()
                .map(|steps| {
                    steps
                        .iter()
                        .map(|s| {
                            serde_json::json!({ "from": s.from, "to": s.to, "specifier": s.specifier })
                        })
                        .collect()
                })
                .collect();
            serde_json::json!({ "files": r.files, "reason": r.reason, "loops": loops })
        })
        .collect();
    serde_json::to_string_pretty(&json).expect("strings serialize")
}

pub fn print_saved(reports: &[CycleReport], path: &Path) {
    println!(
        "Found {} group{} of files with circular dependencies, saved to {}",
        reports.len(),
        plural(reports.len()),
        path.display(),
    );
}

pub fn print_reports(reports: &[CycleReport], files_analyzed: usize) {
    if reports.is_empty() {
        println!("No circular dependencies found ({files_analyzed} source files analyzed).");
        return;
    }

    println!(
        "Found {} group{} of files with circular dependencies ({files_analyzed} source files analyzed):\n",
        reports.len(),
        plural(reports.len()),
    );
    for (i, report) in reports.iter().enumerate() {
        println!("{}.", i + 1);
        for file in &report.files {
            println!("   {file}");
        }
        println!("   Why: {}", report.reason);
        println!();
    }
}

/// Every analyzed file with its imports (and the files they resolve to) and exports.
/// With `verbose`, the selected files whose language is not supported come last.
pub fn print_listing(sources: &Sources, all_files: &[PathBuf], root: &Path, verbose: bool) {
    for (path, file) in sources {
        println!("{} ({})", relative(path, root), file.language.name());

        let imports: Vec<String> = file
            .module
            .imports
            .iter()
            .zip(&file.targets)
            .map(|(import, target)| match target {
                Some(target) => format!("{import} → {}", relative(target, root)),
                None => import.clone(),
            })
            .collect();
        print_list("imports", &imports);
        print_list("exports", &file.module.exports);
        println!();
    }

    if verbose {
        for path in all_files
            .iter()
            .filter(|p| Language::from_path(p).is_none())
        {
            println!("{} (unsupported)", relative(path, root));
        }
        println!();
    }
}

fn print_list(label: &str, items: &[String]) {
    if items.is_empty() {
        println!("  {label}: -");
    } else {
        println!("  {label}:");
        for item in items {
            println!("    {item}");
        }
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}
