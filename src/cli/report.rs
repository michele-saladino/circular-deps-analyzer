//! Turns cycle groups into reports with paths relative to the project root.

use std::path::Path;

use crate::cycles::CycleGroup;

/// One group of files with circular dependencies, ready to display.
pub struct CycleReport {
    /// Paths relative to the analyzed root.
    pub files: Vec<String>,
    /// The import chain(s) that make these files depend on each other.
    pub reason: String,
    /// The same loops as `reason`, one import per step.
    pub loops: Vec<Vec<LoopStep>>,
}

/// `from` imports `to` by writing `specifier`. Paths are relative to the analyzed root.
pub struct LoopStep {
    pub from: String,
    pub to: String,
    pub specifier: String,
}

/// `path` relative to `root`, or unchanged when it is outside `root`.
pub fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

pub fn reports(groups: &[CycleGroup], root: &Path) -> Vec<CycleReport> {
    groups
        .iter()
        .map(|group| CycleReport {
            files: group.files.iter().map(|f| relative(f, root)).collect(),
            reason: explain(group, root),
            loops: group
                .loops
                .iter()
                .map(|steps| {
                    steps
                        .iter()
                        .map(|step| LoopStep {
                            from: relative(&step.from, root),
                            to: relative(&step.to, root),
                            specifier: step.specifier.clone(),
                        })
                        .collect()
                })
                .collect(),
        })
        .collect()
}

/// `a.ts imports b.ts (`./b`), which imports a.ts (`./a`).`
/// Groups that need several loops to cover every file get one sentence per loop.
fn explain(group: &CycleGroup, root: &Path) -> String {
    group
        .loops
        .iter()
        .map(|steps| {
            let mut sentence = relative(&steps[0].from, root);
            for (i, step) in steps.iter().enumerate() {
                let joiner = if i == 0 {
                    " imports"
                } else {
                    ", which imports"
                };
                sentence.push_str(&format!(
                    "{joiner} {} (`{}`)",
                    relative(&step.to, root),
                    step.specifier
                ));
            }
            sentence.push('.');
            sentence
        })
        .collect::<Vec<_>>()
        .join(" ")
}
