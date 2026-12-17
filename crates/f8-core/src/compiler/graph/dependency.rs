use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use indexmap::{IndexMap, IndexSet};
use petgraph::graph::{DiGraph, NodeIndex};

use crate::compiler::ir::cell::CellGrid;
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;

use super::error::GraphError;
use super::resolve::resolve_cell_dependencies;

/// Directed cell dependency graph enforcing FAST Standard acyclicity.
///
/// Nodes represent discrete cell coordinates across tables, and directed edges
/// `A -> B` signify that cell `B` references and depends on cell `A` (i.e. `A` must
/// be evaluated before `B`).
#[derive(Debug, Clone)]
pub struct DependencyGraph {
    graph: DiGraph<CellId, ()>,
    node_indices: IndexMap<CellId, NodeIndex>,
    topological_order: Vec<CellId>,
    topo_rank: Vec<usize>,
}

impl DependencyGraph {
    /// Builds and validates a dependency graph directly from a compiled `CellGrid` and `SymbolTable`.
    ///
    /// Automatically performs formula reference resolution (Pass 3A), constructs the
    /// directed graph, computes the topological calculation order via Kahn's algorithm,
    /// and extracts a cycle trace via Tarjan's SCC if any node remains unvisited.
    pub fn from_grid(grid: &CellGrid, symbol_table: &SymbolTable) -> Result<Self, GraphError> {
        let dependencies = resolve_cell_dependencies(grid, symbol_table)?;
        Self::from_dependencies(grid, &dependencies)
    }

    /// Builds and validates a dependency graph from a `CellGrid` and pre-resolved dependency mappings.
    ///
    /// Enforces FAST Standard (Section 2.01) zero-circularity.
    pub fn from_dependencies(
        grid: &CellGrid,
        dependencies: &IndexMap<CellId, IndexSet<CellId>>,
    ) -> Result<Self, GraphError> {
        let mut graph = DiGraph::<CellId, ()>::new();
        let mut node_indices = IndexMap::with_capacity(grid.len());

        // 1. Populate nodes from CellGrid in declaration order
        for cell in grid.values() {
            let idx = graph.add_node(cell.id.clone());
            node_indices.insert(cell.id.clone(), idx);
        }

        // 2. Insert directed edges (A -> B: A is dependency of B, B depends on A)
        for (dependent, deps) in dependencies {
            let Some(&target_idx) = node_indices.get(dependent) else {
                continue;
            };

            for dep in deps {
                if let Some(&source_idx) = node_indices.get(dep)
                    && !graph.contains_edge(source_idx, target_idx)
                {
                    graph.add_edge(source_idx, target_idx, ());
                }
            }
        }

        // 3. Deterministic topological sorting via Kahn's algorithm with declaration-order tie-breaking
        let order_indices = compute_stable_toposort(&graph);

        // 4. An incomplete topological sort guarantees at least one cycle; extract its trace via Tarjan's SCC
        if order_indices.len() != graph.node_count() {
            return Err(GraphError::circular_dependency(extract_first_cycle(&graph)));
        }

        let mut topological_order = Vec::with_capacity(order_indices.len());
        let mut topo_rank = vec![0usize; graph.node_count()];
        for (rank, idx) in order_indices.into_iter().enumerate() {
            if let Some(slot) = topo_rank.get_mut(idx.index()) {
                *slot = rank;
            }
            if let Some(cell) = graph.node_weight(idx) {
                topological_order.push(cell.clone());
            }
        }

        Ok(Self {
            graph,
            node_indices,
            topological_order,
            topo_rank,
        })
    }

    /// Returns the graph node index for a cell coordinate, if present.
    #[must_use]
    pub(crate) fn node_index(&self, cell: &CellId) -> Option<NodeIndex> {
        self.node_indices.get(cell).copied()
    }

    /// Returns the cell coordinate stored at `idx`, if present.
    #[must_use]
    pub(crate) fn cell_id(&self, idx: NodeIndex) -> Option<&CellId> {
        self.graph.node_weight(idx)
    }

    /// Returns the precomputed topological rank for a graph node index, or `None` if out of bounds.
    #[must_use]
    pub(crate) fn topo_rank(&self, idx: NodeIndex) -> Option<usize> {
        self.topo_rank.get(idx.index()).copied()
    }

    /// Collects all unpinned downstream dependents reachable from `changed_seeds`, sorted
    /// deterministically by precomputed `topo_rank`.
    ///
    /// Always expands outgoing edges from every seed in `changed_seeds` (so re-overriding an
    /// already-pinned cell still propagates downstream), while stopping before any outgoing
    /// neighbor present in `all_pinned`.
    #[must_use]
    pub(crate) fn dirty_dependents(
        &self,
        changed_seeds: &[NodeIndex],
        all_pinned: &HashSet<NodeIndex>,
    ) -> Vec<NodeIndex> {
        if changed_seeds.is_empty() {
            return Vec::new();
        }

        let mut expanded_seeds: HashSet<NodeIndex> = HashSet::with_capacity(changed_seeds.len());
        let mut queue: VecDeque<NodeIndex> = VecDeque::with_capacity(changed_seeds.len());
        for &seed in changed_seeds {
            if expanded_seeds.insert(seed) {
                queue.push_back(seed);
            }
        }

        let mut visited: HashSet<NodeIndex> = HashSet::new();
        let mut dirty: Vec<NodeIndex> = Vec::new();

        while let Some(node) = queue.pop_front() {
            for neighbor in self
                .graph
                .neighbors_directed(node, petgraph::Direction::Outgoing)
            {
                if all_pinned.contains(&neighbor) {
                    continue;
                }
                if visited.insert(neighbor) {
                    dirty.push(neighbor);
                    queue.push_back(neighbor);
                }
            }
        }

        dirty.sort_unstable_by_key(|&idx| self.topo_rank(idx).unwrap_or(usize::MAX));
        dirty
    }

    /// Returns the verified topological evaluation order of all cells in the model.
    pub fn topological_order(&self) -> &[CellId] {
        &self.topological_order
    }

    /// Returns the incoming dependencies of the given cell (cells that must be computed before it)
    /// in formula reference order.
    pub fn dependencies_of(&self, cell: &CellId) -> Vec<&CellId> {
        let Some(&idx) = self.node_indices.get(cell) else {
            return Vec::new();
        };

        let mut deps: Vec<&CellId> = self
            .graph
            .neighbors_directed(idx, petgraph::Direction::Incoming)
            .map(|n| &self.graph[n])
            .collect();
        deps.reverse();
        deps
    }

    /// Returns the outgoing dependents of the given cell (cells that depend on its value)
    /// in grid declaration order.
    pub fn dependents_of(&self, cell: &CellId) -> Vec<&CellId> {
        let Some(&idx) = self.node_indices.get(cell) else {
            return Vec::new();
        };

        let mut deps: Vec<&CellId> = self
            .graph
            .neighbors_directed(idx, petgraph::Direction::Outgoing)
            .map(|n| &self.graph[n])
            .collect();
        deps.reverse();
        deps
    }

    /// Returns the total number of cell nodes registered in the graph.
    pub fn node_count(&self) -> usize {
        self.graph.node_count()
    }

    /// Returns the total number of dependency edges in the graph.
    pub fn edge_count(&self) -> usize {
        self.graph.edge_count()
    }

    /// Returns a reference to the underlying `petgraph::graph::DiGraph`.
    pub fn inner(&self) -> &DiGraph<CellId, ()> {
        &self.graph
    }
}

impl PartialEq for DependencyGraph {
    fn eq(&self, other: &Self) -> bool {
        if self.topological_order != other.topological_order
            || self.node_count() != other.node_count()
            || self.edge_count() != other.edge_count()
        {
            return false;
        }
        for (cell, _) in &self.node_indices {
            let self_deps: HashSet<&CellId> = self.dependencies_of(cell).into_iter().collect();
            let other_deps: HashSet<&CellId> = other.dependencies_of(cell).into_iter().collect();
            if self_deps != other_deps {
                return false;
            }
        }
        true
    }
}

/// Extracts a deterministic simple cycle path from a graph proven cyclic by Kahn's algorithm.
fn extract_first_cycle(graph: &DiGraph<CellId, ()>) -> Vec<CellId> {
    for scc in petgraph::algo::tarjan_scc(graph) {
        if let Some(cycle) = find_cycle_in_scc(graph, &scc) {
            return cycle;
        }
    }
    unreachable!("Kahn's algorithm left unvisited nodes, so at least one cyclic SCC must exist")
}

/// Reconstructs an ordered simple cycle loop from nodes in an SCC.
///
/// Every node in a multi-node SCC has at least one outgoing edge inside the SCC, so greedily
/// following the lexicographically smallest in-SCC outgoing neighbor terminates in a simple
/// cycle without backtracking.
fn find_cycle_in_scc(graph: &DiGraph<CellId, ()>, scc: &[NodeIndex]) -> Option<Vec<CellId>> {
    match scc {
        [] => None,
        &[node] => {
            if graph.contains_edge(node, node) {
                let cell = graph[node].clone();
                Some(vec![cell.clone(), cell])
            } else {
                None
            }
        }
        nodes => {
            let scc_set: HashSet<NodeIndex> = nodes.iter().copied().collect();
            let mut current = *nodes.iter().min_by(|&&a, &&b| graph[a].cmp(&graph[b]))?;
            let mut path: Vec<NodeIndex> = Vec::with_capacity(nodes.len());
            let mut positions: HashMap<NodeIndex, usize> = HashMap::with_capacity(nodes.len());

            loop {
                if let Some(&pos) = positions.get(&current) {
                    let mut cycle: Vec<CellId> =
                        path[pos..].iter().map(|&n| graph[n].clone()).collect();
                    cycle.push(graph[current].clone());
                    return Some(cycle);
                }

                positions.insert(current, path.len());
                path.push(current);
                current = graph
                    .neighbors_directed(current, petgraph::Direction::Outgoing)
                    .filter(|v| scc_set.contains(v))
                    .min_by(|&a, &b| graph[a].cmp(&graph[b]))?;
            }
        }
    }
}

/// Computes a stable topological sort using Kahn's algorithm with declaration-order tie-breaking.
///
/// Returns fewer than `graph.node_count()` entries iff `graph` contains at least one cycle.
fn compute_stable_toposort(graph: &DiGraph<CellId, ()>) -> Vec<NodeIndex> {
    let node_count = graph.node_count();
    let mut in_degrees = vec![0usize; node_count];

    for idx in graph.node_indices() {
        in_degrees[idx.index()] = graph
            .neighbors_directed(idx, petgraph::Direction::Incoming)
            .count();
    }

    // Min-heap ordered by declaration NodeIndex ensures deterministic, stable evaluation order
    let mut ready = BinaryHeap::new();
    for idx in graph.node_indices() {
        if in_degrees[idx.index()] == 0 {
            ready.push(Reverse(idx.index()));
        }
    }

    let mut order = Vec::with_capacity(node_count);

    while let Some(Reverse(idx_raw)) = ready.pop() {
        let idx = NodeIndex::new(idx_raw);
        order.push(idx);

        // Sort neighbors deterministically by declaration NodeIndex
        let mut neighbors: Vec<NodeIndex> = graph
            .neighbors_directed(idx, petgraph::Direction::Outgoing)
            .collect();
        neighbors.sort_by_key(|n| n.index());

        for neighbor in neighbors {
            let n_raw = neighbor.index();
            in_degrees[n_raw] -= 1;
            if in_degrees[n_raw] == 0 {
                ready.push(Reverse(n_raw));
            }
        }
    }

    order
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use super::*;
    use crate::compiler::ir::expand::expand_grid;
    use crate::model::id::{ColId, SheetId, TableId};
    use crate::model::table::{CellInput, ColumnSpec, RowSpec, TableSpec};

    fn build_graph(rows: Vec<(&str, Option<&str>, Option<f64>)>) -> DependencyGraph {
        let row_specs = rows
            .into_iter()
            .map(|(row_id, expr_opt, lit_opt)| {
                let mut cells = IndexMap::new();
                if let Some(num) = lit_opt {
                    cells.insert(ColId::from("c1"), CellInput::number(num));
                }
                let mut row = RowSpec::new(row_id).with_cells(cells);
                if let Some(expr) = expr_opt {
                    row = row.with_expr(expr);
                }
                row
            })
            .collect();

        let table = TableSpec {
            id: TableId::from("T"),
            title: "T".into(),
            subtitles: Vec::new(),
            currency: None,
            collapsible: false,
            columns: vec![ColumnSpec::new("c1")],
            rows: row_specs,
            conditional_formats: Vec::new(),
        };

        let mut symbols = SymbolTable::new();
        symbols
            .register_table(SheetId::from("Sheet1"), &table)
            .expect("register table");
        let grid = expand_grid(&symbols, &[table]).expect("expand grid");
        DependencyGraph::from_grid(&grid, &symbols).expect("build graph")
    }

    #[test]
    fn test_node_index_and_topo_rank_match_topological_order() {
        // Declare dependents before precedents to verify topo_rank follows topological order, not declaration order
        let graph = build_graph(vec![
            ("d", Some("T[\"b\", @col] + T[\"c\", @col]"), None),
            ("c", Some("T[\"a\", @col] * 3"), None),
            ("b", Some("T[\"a\", @col] * 2"), None),
            ("a", None, Some(10.0)),
        ]);

        for (expected_rank, cell) in graph.topological_order().iter().enumerate() {
            let idx = graph.node_index(cell).expect("node index exists");
            assert_eq!(graph.topo_rank(idx), Some(expected_rank));
            assert_eq!(graph.cell_id(idx), Some(cell));
        }

        // Unknown cell and out-of-bounds NodeIndex are panic-free
        assert_eq!(graph.node_index(&CellId::new("T", "missing", "c1")), None);
        assert_eq!(graph.topo_rank(NodeIndex::new(9_999)), None);
        assert_eq!(graph.cell_id(NodeIndex::new(9_999)), None);
    }

    #[test]
    fn test_dirty_dependents_diamond_graph_dedup_and_deterministic_order() {
        // Diamond: a -> b, a -> c, b -> d, c -> d, plus unrelated u
        let graph = build_graph(vec![
            ("d", Some("T[\"b\", @col] + T[\"c\", @col]"), None),
            ("b", Some("T[\"a\", @col] + 1"), None),
            ("c", Some("T[\"a\", @col] + 2"), None),
            ("a", None, Some(10.0)),
            ("u", None, Some(99.0)),
        ]);

        let a = graph.node_index(&CellId::new("T", "a", "c1")).unwrap();
        let b = graph.node_index(&CellId::new("T", "b", "c1")).unwrap();
        let c = graph.node_index(&CellId::new("T", "c", "c1")).unwrap();
        let d = graph.node_index(&CellId::new("T", "d", "c1")).unwrap();

        let pinned: HashSet<NodeIndex> = [a].into_iter().collect();
        let dirty = graph.dirty_dependents(&[a, a], &pinned);

        assert_eq!(dirty, vec![b, c, d]);
        // Strictly ascending by topo_rank
        for pair in dirty.windows(2) {
            assert!(graph.topo_rank(pair[0]).unwrap() < graph.topo_rank(pair[1]).unwrap());
        }
    }

    #[test]
    fn test_dirty_dependents_pin_barriers_partial_and_full() {
        // Diamond: a -> b -> d and a -> c -> d, plus chain d -> e
        let graph = build_graph(vec![
            ("a", None, Some(1.0)),
            ("b", Some("T[\"a\", @col] + 1"), None),
            ("c", Some("T[\"a\", @col] + 2"), None),
            ("d", Some("T[\"b\", @col] + T[\"c\", @col]"), None),
            ("e", Some("T[\"d\", @col] * 2"), None),
        ]);

        let a = graph.node_index(&CellId::new("T", "a", "c1")).unwrap();
        let b = graph.node_index(&CellId::new("T", "b", "c1")).unwrap();
        let c = graph.node_index(&CellId::new("T", "c", "c1")).unwrap();
        let d = graph.node_index(&CellId::new("T", "d", "c1")).unwrap();
        let e = graph.node_index(&CellId::new("T", "e", "c1")).unwrap();

        // Pinning b skips b, but d and e are still reached via c
        let pinned_b: HashSet<NodeIndex> = [a, b].into_iter().collect();
        assert_eq!(graph.dirty_dependents(&[a], &pinned_b), vec![c, d, e]);

        // Pinning both b and c blocks all downstream nodes
        let pinned_bc: HashSet<NodeIndex> = [a, b, c].into_iter().collect();
        assert!(graph.dirty_dependents(&[a], &pinned_bc).is_empty());

        // Pinning d stops propagation before e while still marking b and c dirty
        let pinned_d: HashSet<NodeIndex> = [a, d].into_iter().collect();
        assert_eq!(graph.dirty_dependents(&[a], &pinned_d), vec![b, c]);
    }

    #[test]
    fn test_dirty_dependents_reoverriding_pinned_seed_propagates() {
        // Chain: a -> b -> c -> d
        let graph = build_graph(vec![
            ("a", None, Some(1.0)),
            ("b", Some("T[\"a\", @col] * 2"), None),
            ("c", Some("T[\"b\", @col] + 5"), None),
            ("d", Some("T[\"c\", @col] + 1"), None),
        ]);

        let b = graph.node_index(&CellId::new("T", "b", "c1")).unwrap();
        let c = graph.node_index(&CellId::new("T", "c", "c1")).unwrap();
        let d = graph.node_index(&CellId::new("T", "d", "c1")).unwrap();

        // b is already in all_pinned, and b is the changed seed: must still expand b -> c -> d
        let pinned: HashSet<NodeIndex> = [b].into_iter().collect();
        assert_eq!(graph.dirty_dependents(&[b], &pinned), vec![c, d]);

        // Empty seeds returns empty vec
        assert!(graph.dirty_dependents(&[], &pinned).is_empty());
    }

    #[test]
    fn test_dirty_dependents_multiple_seeds_ancestor_and_descendant() {
        // Graph: a -> b -> c -> d, a -> e -> d, plus unrelated u
        let graph = build_graph(vec![
            ("d", Some("T[\"c\", @col] + T[\"e\", @col]"), None),
            ("c", Some("T[\"b\", @col] + 1"), None),
            ("b", Some("T[\"a\", @col] * 2"), None),
            ("e", Some("T[\"a\", @col] * 3"), None),
            ("a", None, Some(1.0)),
            ("u", None, Some(99.0)),
        ]);

        let a = graph.node_index(&CellId::new("T", "a", "c1")).unwrap();
        let b = graph.node_index(&CellId::new("T", "b", "c1")).unwrap();
        let c = graph.node_index(&CellId::new("T", "c", "c1")).unwrap();
        let d = graph.node_index(&CellId::new("T", "d", "c1")).unwrap();
        let e = graph.node_index(&CellId::new("T", "e", "c1")).unwrap();

        // Ancestor a and descendant c both changed & pinned:
        // a reaches b and e (stopping before pinned c), c expands to d; d is deduplicated & topo-sorted
        let pinned_ac: HashSet<NodeIndex> = [a, c].into_iter().collect();
        let dirty_ac = graph.dirty_dependents(&[a, c], &pinned_ac);
        assert_eq!(dirty_ac, vec![b, e, d]);
        for pair in dirty_ac.windows(2) {
            assert!(graph.topo_rank(pair[0]).unwrap() < graph.topo_rank(pair[1]).unwrap());
        }

        // Ancestor a and direct child b both changed & pinned:
        // a stops at pinned b but reaches e -> d; b expands to c -> d; b excluded from dirty
        let pinned_ab: HashSet<NodeIndex> = [a, b].into_iter().collect();
        let dirty_ab = graph.dirty_dependents(&[a, b], &pinned_ab);
        assert_eq!(dirty_ab, vec![c, e, d]);
        for pair in dirty_ab.windows(2) {
            assert!(graph.topo_rank(pair[0]).unwrap() < graph.topo_rank(pair[1]).unwrap());
        }

        // Pure chain a -> b -> c -> d with non-adjacent seeds [a, c] produces [b, d]
        let chain = build_graph(vec![
            ("d", Some("T[\"c\", @col] + 1"), None),
            ("c", Some("T[\"b\", @col] + 1"), None),
            ("b", Some("T[\"a\", @col] + 1"), None),
            ("a", None, Some(1.0)),
        ]);
        let ca = chain.node_index(&CellId::new("T", "a", "c1")).unwrap();
        let cb = chain.node_index(&CellId::new("T", "b", "c1")).unwrap();
        let cc = chain.node_index(&CellId::new("T", "c", "c1")).unwrap();
        let cd = chain.node_index(&CellId::new("T", "d", "c1")).unwrap();
        let chain_pinned: HashSet<NodeIndex> = [ca, cc].into_iter().collect();
        assert_eq!(
            chain.dirty_dependents(&[ca, cc], &chain_pinned),
            vec![cb, cd]
        );
    }
}
