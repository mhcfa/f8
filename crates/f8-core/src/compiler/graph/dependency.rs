use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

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
        let topological_order = compute_stable_toposort(&graph);

        // 4. An incomplete topological sort guarantees at least one cycle; extract its trace via Tarjan's SCC
        if topological_order.len() != graph.node_count() {
            return Err(GraphError::circular_dependency(extract_first_cycle(&graph)));
        }

        Ok(Self {
            graph,
            node_indices,
            topological_order,
        })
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
fn compute_stable_toposort(graph: &DiGraph<CellId, ()>) -> Vec<CellId> {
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
        order.push(graph[idx].clone());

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
