//! End-to-end tests: run the built binary on real folders and check what it reports.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_circular-deps-analyzer");

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("eslint-plugin/test/fixtures")
}

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).expect("stdout is JSON")
}

/// A temporary project folder, deleted when dropped.
struct TempProject(PathBuf);

impl TempProject {
    /// `files` are `(relative path, contents)` pairs. `name` must be unique per test.
    fn new(name: &str, files: &[(String, String)]) -> Self {
        let root = std::env::temp_dir().join(format!("cda-cli-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, contents) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        // Canonical, like the paths the binary works with (`/tmp` is a link on macOS).
        Self(root.canonicalize().unwrap())
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn files(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(p, c)| (p.to_string(), c.to_string()))
        .collect()
}

#[test]
fn reports_a_cycle_across_folders() {
    let output = run(&["cycle", "--json=-"], &fixtures());
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        json(&output),
        serde_json::json!([{
            "files": ["a.js", "sub/b.js", "sub/c.js"],
            "reason": "a.js imports sub/b.js (`./sub/b`), which imports sub/c.js (`./c`), which imports a.js (`../a`).",
            "loops": [[
                { "from": "a.js", "to": "sub/b.js", "specifier": "./sub/b" },
                { "from": "sub/b.js", "to": "sub/c.js", "specifier": "./c" },
                { "from": "sub/c.js", "to": "a.js", "specifier": "../a" },
            ]],
        }])
    );
}

#[test]
fn succeeds_when_there_are_no_cycles() {
    let output = run(&["clean"], &fixtures());
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        "No circular dependencies found (2 source files analyzed).\n"
    );
}

#[test]
fn prints_a_readable_report() {
    let output = run(&["cycle"], &fixtures());
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.starts_with(
        "Found 1 group of files with circular dependencies (3 source files analyzed):\n"
    ));
    assert!(text.contains("   a.js\n   sub/b.js\n   sub/c.js\n"));
    assert!(text.contains("   Why: a.js imports sub/b.js (`./sub/b`)"));
}

#[test]
fn only_selected_files_take_part() {
    // Without `a.js` the loop through `sub/` is broken.
    let output = run(&["cycle/sub", "--root=cycle", "--json=-"], &fixtures());
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(json(&output), serde_json::json!([]));
}

#[test]
fn lists_imports_exports_and_resolutions() {
    let project = TempProject::new(
        "list",
        &files(&[
            (
                "a.ts",
                "import { b } from './lib/b';\nimport fs from 'fs';\nexport const a = 1;\n",
            ),
            ("lib/b.ts", "export function b() {}\n"),
            ("notes.txt", "hello\n"),
        ]),
    );
    let output = run(&[".", "--list", "--verbose"], &project.0);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.contains(
        "a.ts (TypeScript)\n  imports:\n    ./lib/b → lib/b.ts\n    fs\n  exports:\n    a\n"
    ));
    assert!(text.contains("lib/b.ts (TypeScript)\n  imports: -\n  exports:\n    b\n"));
    assert!(text.contains("notes.txt (unsupported)\n"));
}

#[test]
fn saves_json_to_a_file() {
    let project = TempProject::new(
        "json-file",
        &files(&[("a.py", "from b import x\n"), ("b.py", "import a\nx = 1\n")]),
    );
    let output = run(&[".", "--json=out/report.json"], &project.0);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "Found 1 group of files with circular dependencies, saved to out/report.json\n"
    );
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(project.0.join("out/report.json")).unwrap())
            .unwrap();
    assert_eq!(saved[0]["files"], serde_json::json!(["a.py", "b.py"]));
}

#[test]
fn finds_cycles_spread_over_many_folders() {
    // A deep and wide tree, so the analysis runs on many threads. Each file imports the
    // next one, and the last imports the first: one loop through every file.
    let mut paths = Vec::new();
    for depth in 0..6 {
        for width in 0..8 {
            paths.push(format!("{}w{width}/f.js", "d/".repeat(depth)));
        }
    }
    let project_files: Vec<(String, String)> = paths
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let next = &paths[(i + 1) % paths.len()];
            let up = "../".repeat(path.matches('/').count());
            (path.clone(), format!("import './{up}{next}';\n"))
        })
        .collect();
    // An unrelated pair in its own folders forms a second, separate cycle.
    let mut project_files = project_files;
    project_files.extend(files(&[
        ("other/x/x.js", "import '../y/y.js';\n"),
        ("other/y/y.js", "import '../x/x.js';\n"),
        ("other/z.js", "import './x/x.js';\n"),
    ]));
    let project = TempProject::new("many-folders", &project_files);

    let output = run(&[".", "--json=-"], &project.0);
    assert_eq!(output.status.code(), Some(1));
    let reports = json(&output);
    let groups = reports.as_array().unwrap();
    assert_eq!(groups.len(), 2);

    let mut expected: Vec<&str> = paths.iter().map(String::as_str).collect();
    expected.sort();
    assert_eq!(groups[0]["files"], serde_json::json!(expected));
    assert_eq!(groups[0]["loops"][0].as_array().unwrap().len(), paths.len());
    assert_eq!(
        groups[1]["files"],
        serde_json::json!(["other/x/x.js", "other/y/y.js"])
    );

    // Running again gives exactly the same report, whatever order the threads finish in.
    for _ in 0..3 {
        assert_eq!(
            stdout(&run(&[".", "--json=-"], &project.0)),
            stdout(&output)
        );
    }
}

#[test]
fn respects_gitignore_and_always_ignored_folders() {
    let project = TempProject::new(
        "ignored",
        &files(&[
            (".gitignore", "generated/\n"),
            (
                "a.js",
                "import './generated/b.js';\nimport './node_modules/c.js';\n",
            ),
            ("generated/b.js", "import '../a.js';\n"),
            ("node_modules/c.js", "import '../a.js';\n"),
        ]),
    );
    // `ignore` only applies `.gitignore` inside a git repository.
    fs::create_dir(project.0.join(".git")).unwrap();
    let output = run(&["."], &project.0);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        "No circular dependencies found (1 source files analyzed).\n"
    );
}

#[test]
fn fails_on_a_missing_path() {
    let output = run(&["does-not-exist"], &fixtures());
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("error: does-not-exist:"));
}
