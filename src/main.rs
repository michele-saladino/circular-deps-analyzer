mod cycles;
mod lang;
mod scanner;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

use lang::{Language, ParsedModule, Project};

/// Find circular dependencies in a project
#[derive(Parser, Debug)]
#[command(version, about)]
struct Cli {
    /// Root directory to analyze
    path: PathBuf,

    /// Also list every file with its imports and exports
    #[arg(short, long)]
    list: bool,

    /// Save the cycles to `circular-deps.json` in the current folder
    /// (an array of `{ files, reason }` objects)
    #[arg(long)]
    json: bool,

    /// With --list, also show files whose type is not supported
    #[arg(short, long)]
    verbose: bool,
}

struct SourceFile {
    path: PathBuf,
    language: Language,
    module: ParsedModule,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let root = match cli.path.canonicalize() {
        Ok(root) => root,
        Err(err) => {
            eprintln!("error: {}: {err}", cli.path.display());
            return ExitCode::from(2);
        }
    };

    let all_files = scanner::scan(&root);
    let sources = parse_sources(&all_files);
    let project = Project::new(root.clone(), all_files.iter().cloned().collect());

    let graph = build_graph(&sources, &project);

    if cli.list {
        print_listing(&sources, &all_files, &project, &cli);
    }

    let relative = |path: &Path| path.strip_prefix(&root).unwrap_or(path).display().to_string();
    let reports: Vec<CycleReport> = cycles::find_cycles(&graph)
        .iter()
        .map(|group| CycleReport {
            files: group.files.iter().map(|f| relative(f)).collect(),
            reason: explain(group, &relative),
        })
        .collect();

    if cli.json {
        if let Err(err) = save_json(&reports) {
            eprintln!("error: could not write {JSON_FILE}: {err}");
            return ExitCode::from(2);
        }
        println!(
            "Found {} group{} of files with circular dependencies, saved to {JSON_FILE}",
            reports.len(),
            if reports.len() == 1 { "" } else { "s" },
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

/// Written by `--json`, relative to the current working directory.
const JSON_FILE: &str = "circular-deps.json";

fn save_json(reports: &[CycleReport]) -> std::io::Result<()> {
    let json: Vec<serde_json::Value> = reports
        .iter()
        .map(|r| serde_json::json!({ "files": r.files, "reason": r.reason }))
        .collect();
    let text = serde_json::to_string_pretty(&json).expect("strings serialize");
    fs::write(JSON_FILE, text + "\n")
}

/// One group of files with circular dependencies, ready to display.
struct CycleReport {
    /// Paths relative to the analyzed root.
    files: Vec<String>,
    /// The import chain(s) that make these files depend on each other.
    reason: String,
}

/// Each file mapped to the imports that resolve to other project files.
/// When several imports point to the same file, the first one is kept.
fn build_graph(sources: &[SourceFile], project: &Project) -> cycles::Graph {
    sources
        .iter()
        .map(|file| {
            let mut imports: Vec<cycles::Import> = Vec::new();
            for specifier in &file.module.imports {
                let Some(target) = file.language.resolve(specifier, &file.path, project) else {
                    continue;
                };
                if !imports.iter().any(|i| i.target == target) {
                    imports.push(cycles::Import { target, specifier: specifier.clone() });
                }
            }
            (file.path.clone(), imports)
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
                let joiner = if i == 0 { " imports" } else { ", which imports" };
                sentence.push_str(&format!("{joiner} {} (`{}`)", relative(&step.to), step.specifier));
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

fn parse_sources(files: &[PathBuf]) -> Vec<SourceFile> {
    files
        .iter()
        .filter_map(|path| {
            let language = Language::from_path(path)?;
            match fs::read_to_string(path) {
                Ok(source) => Some(SourceFile {
                    path: path.clone(),
                    language,
                    module: language.parse(&source),
                }),
                Err(err) => {
                    eprintln!("warning: could not read {}: {err}", path.display());
                    None
                }
            }
        })
        .collect()
}

fn print_listing(sources: &[SourceFile], all_files: &[PathBuf], project: &Project, cli: &Cli) {
    let relative = |path: &Path| path.strip_prefix(&project.root).unwrap_or(path).display().to_string();

    for file in sources {
        println!("{} ({})", relative(&file.path), file.language.name());

        let imports: Vec<String> = file
            .module
            .imports
            .iter()
            .map(|import| match file.language.resolve(import, &file.path, project) {
                Some(target) => format!("{import} → {}", relative(&target)),
                None => import.clone(),
            })
            .collect();
        print_list("imports", &imports);
        print_list("exports", &file.module.exports);
        println!();
    }

    if cli.verbose {
        for path in all_files.iter().filter(|p| Language::from_path(p).is_none()) {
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
