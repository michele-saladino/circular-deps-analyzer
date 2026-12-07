mod analyze;
mod cycles;
mod lang;
mod scanner;

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

use analyze::Sources;
use lang::{Language, Project};

/// Find circular dependencies in a project
#[derive(Parser, Debug)]
#[command(version, about)]
struct Cli {
    /// Files and/or directories to analyze. Directories are scanned recursively
    /// (respecting `.gitignore`); files are always analyzed, even if ignored.
    /// Only imports between these files are considered.
    #[arg(required = true, num_args = 1..)]
    paths: Vec<PathBuf>,

    /// Project root, used to resolve imports (`tsconfig.json` paths, Python
    /// packages, Rust `crate::`) and to print relative paths. Defaults to the
    /// directory when a single directory is given, else the current directory
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,

    /// Also list every file with its imports and exports
    #[arg(short, long)]
    list: bool,

    /// Save the cycles as JSON (an array of `{ files, reason }` objects).
    /// Defaults to `circular-deps.json` in the current folder; pass
    /// `--json=<FILE>` to choose another path and name, or `--json=-` to print it
    #[arg(
        long,
        value_name = "FILE",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = DEFAULT_JSON_FILE
    )]
    json: Option<PathBuf>,

    /// With --list, also show files whose type is not supported
    #[arg(short, long)]
    verbose: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let canonical = |path: &Path| {
        path.canonicalize()
            .map_err(|err| eprintln!("error: {}: {err}", path.display()))
    };

    let mut selected: BTreeSet<PathBuf> = BTreeSet::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for path in &cli.paths {
        let Ok(path) = canonical(path) else {
            return ExitCode::from(2);
        };
        if path.is_dir() {
            selected.extend(scanner::scan(&path));
            dirs.push(path);
        } else {
            selected.insert(path);
        }
    }

    let root = match &cli.root {
        Some(root) => match canonical(root) {
            Ok(root) if root.is_dir() => root,
            Ok(root) => {
                eprintln!("error: --root {}: not a directory", root.display());
                return ExitCode::from(2);
            }
            Err(()) => return ExitCode::from(2),
        },
        None if cli.paths.len() == 1 && dirs.len() == 1 => dirs[0].clone(),
        None => match std::env::current_dir().and_then(|d| d.canonicalize()) {
            Ok(dir) => dir,
            Err(err) => {
                eprintln!("error: current directory: {err}");
                return ExitCode::from(2);
            }
        },
    };

    // Imports resolve against every project file, so selecting a subset doesn't
    // break resolution (e.g. Rust `crate::` paths through unselected modules).
    let mut project_files: HashSet<PathBuf> = scanner::scan(&root).into_iter().collect();
    project_files.extend(selected.iter().cloned());
    let project = Project::new(root.clone(), project_files);

    let selected_files: Vec<PathBuf> = selected.into_iter().collect();
    let sources = analyze::analyze(&selected_files, &project);
    let graph = build_graph(&sources);

    if cli.list {
        print_listing(&sources, &selected_files, &project, &cli);
    }

    let relative = |path: &Path| {
        path.strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    let reports: Vec<CycleReport> = cycles::find_cycles(&graph)
        .iter()
        .map(|group| CycleReport {
            files: group.files.iter().map(|f| relative(f)).collect(),
            reason: explain(group, &relative),
            loops: group
                .loops
                .iter()
                .map(|steps| {
                    steps
                        .iter()
                        .map(|step| LoopStep {
                            from: relative(&step.from),
                            to: relative(&step.to),
                            specifier: step.specifier.clone(),
                        })
                        .collect()
                })
                .collect(),
        })
        .collect();

    if cli.json.as_deref() == Some(Path::new("-")) {
        println!("{}", reports_json(&reports));
    } else if let Some(json_path) = &cli.json {
        if let Err(err) = save_json(&reports, json_path) {
            eprintln!("error: could not write {}: {err}", json_path.display());
            return ExitCode::from(2);
        }
        println!(
            "Found {} group{} of files with circular dependencies, saved to {}",
            reports.len(),
            if reports.len() == 1 { "" } else { "s" },
            json_path.display(),
        );
    } else {
        print_reports(&reports, sources.len());
    }

    if reports.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Written by `--json` when no file is given, relative to the current working directory.
const DEFAULT_JSON_FILE: &str = "circular-deps.json";

/// Missing parent folders of `path` are created.
fn save_json(reports: &[CycleReport], path: &Path) -> std::io::Result<()> {
    let text = reports_json(reports);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text + "\n")
}

/// `[{ files, reason, loops: [[{ from, to, specifier }]] }]`, pretty-printed.
fn reports_json(reports: &[CycleReport]) -> String {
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

/// One group of files with circular dependencies, ready to display.
struct CycleReport {
    /// Paths relative to the analyzed root.
    files: Vec<String>,
    /// The import chain(s) that make these files depend on each other.
    reason: String,
    /// The same loops as `reason`, one import per step.
    loops: Vec<Vec<LoopStep>>,
}

/// `from` imports `to` by writing `specifier`. Paths are relative to the analyzed root.
struct LoopStep {
    from: String,
    to: String,
    specifier: String,
}

/// Each analyzed file mapped to the imports that resolve to other analyzed files.
/// When several imports point to the same file, the first one is kept.
fn build_graph(sources: &Sources) -> cycles::Graph {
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

/// `a.ts imports b.ts (`./b`), which imports a.ts (`./a`).`
/// Groups that need several loops to cover every file get one sentence per loop.
fn explain(group: &cycles::CycleGroup, relative: &impl Fn(&Path) -> String) -> String {
    group
        .loops
        .iter()
        .map(|steps| {
            let mut sentence = relative(&steps[0].from);
            for (i, step) in steps.iter().enumerate() {
                let joiner = if i == 0 {
                    " imports"
                } else {
                    ", which imports"
                };
                sentence.push_str(&format!(
                    "{joiner} {} (`{}`)",
                    relative(&step.to),
                    step.specifier
                ));
            }
            sentence.push('.');
            sentence
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn print_reports(reports: &[CycleReport], files_analyzed: usize) {
    if reports.is_empty() {
        println!("No circular dependencies found ({files_analyzed} source files analyzed).");
        return;
    }

    println!(
        "Found {} group{} of files with circular dependencies ({files_analyzed} source files analyzed):\n",
        reports.len(),
        if reports.len() == 1 { "" } else { "s" },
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

fn print_listing(sources: &Sources, all_files: &[PathBuf], project: &Project, cli: &Cli) {
    let relative = |path: &Path| {
        path.strip_prefix(&project.root)
            .unwrap_or(path)
            .display()
            .to_string()
    };

    for (path, file) in sources {
        println!("{} ({})", relative(path), file.language.name());

        let imports: Vec<String> = file
            .module
            .imports
            .iter()
            .zip(&file.targets)
            .map(|(import, target)| match target {
                Some(target) => format!("{import} → {}", relative(target)),
                None => import.clone(),
            })
            .collect();
        print_list("imports", &imports);
        print_list("exports", &file.module.exports);
        println!();
    }

    if cli.verbose {
        for path in all_files
            .iter()
            .filter(|p| Language::from_path(p).is_none())
        {
            println!("{} (unsupported)", relative(path));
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
