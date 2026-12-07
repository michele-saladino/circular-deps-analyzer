//! Finds circular dependencies in a file → file dependency graph.
//!
//! Files that depend on each other (directly or indirectly) form a strongly connected
//! component (SCC). Each SCC with more than one file is one group of circular dependencies.
//! To explain a group, we find the shortest import loops inside it until every file in
//! the group appears in at least one loop.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use petgraph::algo::tarjan_scc;
use petgraph::graph::{DiGraph, NodeIndex};

/// One resolved import: the file it points to and the import as written in the source.
pub struct Import {
    pub target: PathBuf,
    pub specifier: String,
}

/// Each file mapped to the imports that resolve to other project files.
pub type Graph = BTreeMap<PathBuf, Vec<Import>>;

/// One edge of a loop: `from` imports `to` by writing `specifier`.
pub struct Step {
    pub from: PathBuf,
    pub to: PathBuf,
    pub specifier: String,
}

pub struct CycleGroup {
    /// The files that depend on each other, sorted.
    pub files: Vec<PathBuf>,
    /// Import loops that together cover every file in `files`. Each loop ends where it starts.
    pub loops: Vec<Vec<Step>>,
}

/// Groups of files with circular dependencies, sorted by their first file.
/// Self-imports must already be removed from `graph`.
pub fn find_cycles(graph: &Graph) -> Vec<CycleGroup> {
    let mut g: DiGraph<&Path, &str> = DiGraph::new();
    let mut nodes: HashMap<&Path, NodeIndex> = HashMap::new();
    let all_paths = graph
        .keys()
        .map(PathBuf::as_path)
        .chain(graph.values().flatten().map(|import| import.target.as_path()));
    for path in all_paths {
        nodes.entry(path).or_insert_with(|| g.add_node(path));
    }
    for (from, imports) in graph {
        for import in imports {
            g.add_edge(nodes[from.as_path()], nodes[import.target.as_path()], &import.specifier);
        }
    }

    let mut groups: Vec<CycleGroup> = tarjan_scc(&g)
        .into_iter()
        .filter(|scc| scc.len() > 1)
        .map(|mut scc| {
            scc.sort_by_key(|&n| g[n]);
            let loops = covering_loops(&g, &scc);
            let to_step = |pair: &[NodeIndex]| {
                let edge = g.find_edge(pair[0], pair[1]).expect("loop follows graph edges");
                Step {
                    from: g[pair[0]].to_path_buf(),
                    to: g[pair[1]].to_path_buf(),
                    specifier: g[edge].to_string(),
                }
            };
            CycleGroup {
                files: scc.iter().map(|&n| g[n].to_path_buf()).collect(),
                loops: loops
                    .iter()
                    .map(|nodes| nodes.windows(2).map(to_step).collect())
                    .collect(),
            }
        })
        .collect();

    groups.sort_by(|a, b| a.files.cmp(&b.files));
    groups
}

/// Shortest loops through the group's files until each file is in at least one loop.
fn covering_loops(g: &DiGraph<&Path, &str>, group: &[NodeIndex]) -> Vec<Vec<NodeIndex>> {
    let members: HashSet<NodeIndex> = group.iter().copied().collect();
    let mut covered: HashSet<NodeIndex> = HashSet::new();
    let mut loops = Vec::new();
    for &start in group {
        if covered.contains(&start) {
            continue;
        }
        let cycle = shortest_cycle(g, start, &members);
        covered.extend(cycle.iter().copied());
        loops.push(cycle);
    }
    loops
}

/// Breadth-first search from `start` back to itself, staying inside `members`.
/// Returns the loop with `start` at both ends.
fn shortest_cycle(
    g: &DiGraph<&Path, &str>,
    start: NodeIndex,
    members: &HashSet<NodeIndex>,
) -> Vec<NodeIndex> {
    let mut came_from: HashMap<NodeIndex, NodeIndex> = HashMap::new();
    let mut queue = VecDeque::from([start]);

    while let Some(current) = queue.pop_front() {
        // Sorted so the reported loop is the same on every run.
        let mut neighbors: Vec<NodeIndex> = g.neighbors(current).collect();
        neighbors.sort_by_key(|&n| g[n]);
        neighbors.dedup();
        for next in neighbors {
            if next == start {
                let mut path = vec![start];
                let mut node = current;
                while node != start {
                    path.push(node);
                    node = came_from[&node];
                }
                path.push(start);
                path.reverse();
                return path;
            }
            if members.contains(&next) && !came_from.contains_key(&next) {
                came_from.insert(next, current);
                queue.push_back(next);
            }
        }
    }
    unreachable!("every node in an SCC lies on a cycle")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(edges: &[(&str, &str)]) -> Graph {
        let mut graph = Graph::new();
        for (from, to) in edges {
            graph.entry(from.into()).or_default().push(Import {
                target: to.into(),
                specifier: format!("./{to}"),
            });
        }
        graph
    }

    fn files(group: &CycleGroup) -> Vec<&str> {
        group.files.iter().map(|p| p.to_str().unwrap()).collect()
    }

    fn loop_files(steps: &[Step]) -> Vec<&str> {
        let mut files = vec![steps[0].from.to_str().unwrap()];
        files.extend(steps.iter().map(|s| s.to.to_str().unwrap()));
        files
    }

    #[test]
    fn no_cycles_in_a_tree() {
        assert!(find_cycles(&graph(&[("a", "b"), ("a", "c"), ("b", "c")])).is_empty());
    }

    #[test]
    fn groups_files_and_explains_with_loops() {
        let cycles = find_cycles(&graph(&[
            ("a", "b"),
            ("b", "c"),
            ("c", "a"),
            ("b", "a"),
            ("x", "y"),
            ("y", "x"),
            ("c", "x"),
        ]));
        assert_eq!(cycles.len(), 2);

        // `a <-> b` is the shortest loop, `c` needs a second loop to be explained.
        assert_eq!(files(&cycles[0]), ["a", "b", "c"]);
        let loops: Vec<Vec<&str>> = cycles[0].loops.iter().map(|l| loop_files(l)).collect();
        assert_eq!(loops, [vec!["a", "b", "a"], vec!["c", "a", "b", "c"]]);
        assert_eq!(cycles[0].loops[0][0].specifier, "./b");

        assert_eq!(files(&cycles[1]), ["x", "y"]);
    }
}
