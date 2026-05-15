# P5-1: Dependency Graph + Stale Cell Cascade

> **Priority:** P5 (Enables topological column ordering, cycle detection, and formalized stale cascade)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Depends on:** [P0-1 Tauri Scaffold](P0-1-tauri-scaffold.md), [P1-3 Cell Status Tracking](P1-3-cell-status-tracking.md)

This guide builds a **petgraph-backed DAG** in the Rust backend that formalizes column-level dependencies (from `@Column` references in prompts) and cell-level parent relationships. It replaces the current ad-hoc BFS on `parent_cell_ids` JSON arrays with a proper graph engine, enabling topological execution ordering, cycle detection, efficient stale cascade propagation, and cascade regeneration.

**Scope:** Rust backend engine only. No frontend/UI changes.

---

## Table of Contents

1. [Architecture: From JSON Arrays to Formal DAG](#1-architecture-from-json-arrays-to-formal-dag)
2. [libSQL: graph\_edges Table Migration](#2-libsql-graph_edges-table-migration)
3. [DependencyGraph Struct + petgraph Types](#3-dependencygraph-struct--petgraph-types)
4. [Graph Construction: Parse @Column → Build DAG Edges](#4-graph-construction-parse-column--build-dag-edges)
5. [Topological Sort (Kahn's) for Execution Order](#5-topological-sort-kahns-for-execution-order)
6. [Cycle Detection (Tarjan's via petgraph)](#6-cycle-detection-tarjans-via-petgraph)
7. [Stale Cascade: BFS from Changed Cell → Mark Downstream Stale](#7-stale-cascade-bfs-from-changed-cell--mark-downstream-stale)
8. [Cascade Regeneration: Topological Order Re-execution](#8-cascade-regeneration-topological-order-re-execution)
9. [Tauri Commands](#9-tauri-commands)
10. [Integration Hooks into P1-3 Status Tracking](#10-integration-hooks-into-p1-3-status-tracking)
11. [Complete Module: src-tauri/src/graph.rs](#11-complete-module-src-taurisrcgraphrs)

---

## 1. Architecture: From JSON Arrays to Formal DAG

### Current State (Pre-P5-1)

hagrid tracks dependencies with two JSON columns:

```
columns.depends_on TEXT DEFAULT '[]'     -- e.g. ["col_uuid_1", "col_uuid_2"]
cells.parent_cell_ids TEXT DEFAULT '[]'  -- e.g. ["cell_uuid_5", "cell_uuid_12"]
```

The stale cascade in P1-3 uses a BFS over `parent_cell_ids` with `json_each()` queries. This works but has limitations:

- **No topological ordering** — column execution order is manual in the Batch Executor
- **Cycle detection is expensive** — requires recursive CTE or iterative BFS with a visited set
- **Stale cascade is depth-blind** — `cascade_depth` is a crude heuristic (`len <= 5 ? 1 : 2`)
- **No regeneration order** — stale cells are marked but not re-executed in correct sequence

### Target State (Post-P5-1)

A `DependencyGraph` backed by `petgraph::StableGraph` that:

1. **Nodes** = Columns (`CellNode`) with metadata (generation status, last hash)
2. **Edges** = Dependency relationships (`DependencyEdge`) with dependency type
3. **Persisted** to `graph_edges` table (syncs with `columns.depends_on` and `cells.parent_cell_ids`)
4. **Provides** topological sort, cycle detection, efficient downstream traversal, and regeneration ordering

```
┌──────────────────────────────────────────────────────────┐
│                    DependencyGraph                        │
│  petgraph::StableGraph<CellNode, DependencyEdge>         │
│                                                          │
│  ┌──────────┐   depends_on    ┌──────────┐              │
│  │ @Industry │ ──────────────→│@Company  │              │
│  │ (node 0)  │                │Name      │              │
│  └──────────┘                │ (node 1)  │              │
│        │                      └────┬─────┘              │
│        │ depends_on                │ depends_on          │
│        ▼                           ▼                     │
│  ┌──────────────────────────────────────┐              │
│  │         @EstimatedBudget             │              │
│  │            (node 2)                  │              │
│  └──────────────────────────────────────┘              │
│                                                          │
│  Operations:                                             │
│    toposort() → [0, 1, 2]  (Kahn's)                     │
│    has_cycle() → false      (Tarjan's)                  │
│    downstream(0) → [1, 2]  (BFS)                        │
│    stale_cascade(0) → mark 1,2 stale                    │
│    regenerate_chain(0) → re-execute [1,2] in order      │
└──────────────────────────────────────────────────────────┘
```

---

## 2. libSQL: graph_edges Table Migration

The `graph_edges` table serves as the persistent backing store for the in-memory `DependencyGraph`. It mirrors `columns.depends_on` but adds edge metadata.

### Migration SQL

```rust
// src-tauri/src/db/migrations.rs — add to existing migration chain

/// Migration P5-1: Create graph_edges table for formal dependency tracking.
pub async fn migrate_graph_edges(db: &libsql::Database) -> Result<()> {
    let conn = db.connect()?;

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS graph_edges (
            id TEXT PRIMARY KEY,                          -- UUID v4
            source_column_id TEXT NOT NULL,               -- from column
            target_column_id TEXT NOT NULL,               -- to column (depends on source)
            grid_id TEXT NOT NULL,                        -- scoped to grid
            dep_type TEXT NOT NULL DEFAULT 'generation',  -- 'generation' | 'validation' | 'formatting'
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (source_column_id) REFERENCES columns(id) ON DELETE CASCADE,
            FOREIGN KEY (target_column_id) REFERENCES columns(id) ON DELETE CASCADE,
            FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE,
            UNIQUE(source_column_id, target_column_id, grid_id)
        );

        CREATE INDEX IF NOT EXISTS idx_graph_edges_grid
            ON graph_edges(grid_id);
        CREATE INDEX IF NOT EXISTS idx_graph_edges_source
            ON graph_edges(grid_id, source_column_id);
        CREATE INDEX IF NOT EXISTS idx_graph_edges_target
            ON graph_edges(grid_id, target_column_id);

        -- Seed from existing columns.depends_on data
        INSERT OR IGNORE INTO graph_edges (id, source_column_id, target_column_id, grid_id)
        SELECT
            lower(hex(randomblob(16))),
            json_each.value AS source_column_id,
            c.id AS target_column_id,
            c.grid_id
        FROM columns c, json_each(c.depends_on)
        WHERE c.depends_on IS NOT NULL
          AND c.depends_on != '[]'
          AND json_each.value IS NOT NULL;
        "
    ).await?;

    Ok(())
}
```

### Rust Struct

```rust
// src-tauri/src/graph/edge.rs

use serde::{Deserialize, Serialize};

/// Persisted edge between two columns in the dependency graph.
/// Maps directly to `graph_edges` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdgeRecord {
    pub id: String,
    pub source_column_id: String,
    pub target_column_id: String,
    pub grid_id: String,
    pub dep_type: DependencyType,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DependencyType {
    /// Column B's cell value is generated based on column A's value
    Generation,
    /// Column B's validation rule references column A
    Validation,
    /// Column B's formatting depends on column A
    Formatting,
}

impl std::fmt::Display for DependencyType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Generation => write!(f, "generation"),
            Self::Validation => write!(f, "validation"),
            Self::Formatting => write!(f, "formatting"),
        }
    }
}
```

---

## 3. DependencyGraph Struct + petgraph Types

```rust
// src-tauri/src/graph/mod.rs

use libsql::Database;
use petgraph::stable_graph::StableGraph;
use petgraph::graph::NodeIndex;
use petgraph::visit::{Dfs, Bfs, Topo, IntoNodeIdentifiers};
use petgraph::algo::{has_path_connecting, toposort, is_cyclic_directed};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

use super::cell::CellStatus;  // from P1-3

// ---------------------------------------------------------------------------
// Node & Edge types for petgraph
// ---------------------------------------------------------------------------

/// A node in the dependency graph represents a column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CellNode {
    pub column_id: String,
    pub column_name: String,
    pub col_type: String,
    /// Hash of the column's generation prompt (for change detection)
    pub prompt_hash: String,
    /// Whether this column has any cells in `error` state
    pub has_errors: bool,
    /// Count of non-empty cells
    pub filled_cells: usize,
    /// Total cells in this column (row_count)
    pub total_cells: usize,
}

/// Directed edge: source_column → target_column means
/// target_column's generation depends on source_column's value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyEdge {
    pub dep_type: DependencyType,
    pub edge_id: String,
}

// ---------------------------------------------------------------------------
// DependencyGraph
// ---------------------------------------------------------------------------

/// The formal dependency DAG for a single grid.
/// Built from `columns.depends_on` and `graph_edges` table.
pub struct DependencyGraph {
    /// petgraph's stable graph — node/edge indices survive removals
    pub graph: StableGraph<CellNode, DependencyEdge>,

    /// column_id → NodeIndex lookup
    pub node_map: HashMap<String, NodeIndex>,

    /// Grid this graph belongs to
    pub grid_id: String,

    /// Whether the graph has been validated (no cycles)
    pub is_valid_dag: bool,

    /// libSQL connection for persistence
    db: Database,
}

impl DependencyGraph {
    /// Create an empty graph for a grid.
    pub fn new(grid_id: String, db: Database) -> Self {
        Self {
            graph: StableGraph::new(),
            node_map: HashMap::new(),
            grid_id,
            is_valid_dag: true,
            db,
        }
    }

    /// Number of columns (nodes) in the graph.
    pub fn node_count(&self) -> usize {
        self.graph.node_count()
    }

    /// Number of dependency edges.
    pub fn edge_count(&self) -> usize {
        self.graph.edge_count()
    }

    /// Get the CellNode for a column_id.
    pub fn get_node(&self, column_id: &str) -> Option<&CellNode> {
        self.node_map
            .get(column_id)
            .and_then(|&idx| self.graph.node_weight(idx))
    }

    /// Get all direct dependents (columns that depend on this one).
    pub fn direct_dependents(&self, column_id: &str) -> Vec<String> {
        let Some(&src_idx) = self.node_map.get(column_id) else {
            return vec![];
        };
        self.graph
            .neighbors_directed(src_idx, petgraph::Direction::Outgoing)
            .filter_map(|ni| self.graph.node_weight(ni))
            .map(|n| n.column_id.clone())
            .collect()
    }

    /// Get all direct dependencies (columns this column depends on).
    pub fn direct_dependencies(&self, column_id: &str) -> Vec<String> {
        let Some(&tgt_idx) = self.node_map.get(column_id) else {
            return vec![];
        };
        self.graph
            .neighbors_directed(tgt_idx, petgraph::Direction::Incoming)
            .filter_map(|ni| self.graph.node_weight(ni))
            .map(|n| n.column_id.clone())
            .collect()
    }
}
```

---

## 4. Graph Construction: Parse @Column → Build DAG Edges

The graph is built from two sources: (a) existing `columns.depends_on` in libSQL, and (b) live column references extracted from generation prompts.

### 4a. Load from libSQL

```rust
// src-tauri/src/graph/build.rs

use super::*;
use libsql::params;

impl DependencyGraph {
    /// Build the full dependency graph for a grid from the database.
    /// 1. Load all columns → create nodes
    /// 2. Load graph_edges → create edges
    /// 3. Validate DAG (cycle check)
    pub async fn build_from_database(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.connect()?;

        // Step 1: Load columns as nodes
        {
            let mut rows = conn
                .query(
                    "SELECT c.id, c.name, c.col_type, c.generation_prompt,
                            COALESCE((SELECT COUNT(*) FROM cells WHERE column_id = c.id AND status != 'empty'), 0) AS filled,
                            COALESCE((SELECT COUNT(*) FROM cells WHERE column_id = c.id), 0) AS total,
                            COALESCE((SELECT COUNT(*) FROM cells WHERE column_id = c.id AND status = 'error'), 0) AS errors
                     FROM columns c
                     WHERE c.grid_id = ?1
                     ORDER BY c.display_order",
                    params![&self.grid_id],
                )
                .await?;

            while let Some(row) = rows.next().await? {
                let col_id: String = row.get(0)?;
                let col_name: String = row.get(1)?;
                let col_type: String = row.get(2)?;
                let prompt: Option<String> = row.get(3)?;
                let filled: i64 = row.get(4)?;
                let total: i64 = row.get(5)?;
                let errors: i64 = row.get(6)?;

                let prompt_hash = hash_prompt(prompt.as_deref().unwrap_or(""));

                let node = CellNode {
                    column_id: col_id.clone(),
                    column_name: col_name,
                    col_type,
                    prompt_hash,
                    has_errors: errors > 0,
                    filled_cells: filled as usize,
                    total_cells: total as usize,
                };

                let idx = self.graph.add_node(node);
                self.node_map.insert(col_id, idx);
            }
        }

        // Step 2: Load edges from graph_edges table
        {
            let mut rows = conn
                .query(
                    "SELECT id, source_column_id, target_column_id, dep_type
                     FROM graph_edges
                     WHERE grid_id = ?1",
                    params![&self.grid_id],
                )
                .await?;

            while let Some(row) = rows.next().await? {
                let edge_id: String = row.get(0)?;
                let src_col: String = row.get(1)?;
                let tgt_col: String = row.get(2)?;
                let dep_type_str: String = row.get(3)?;

                let dep_type = match dep_type_str.as_str() {
                    "validation" => DependencyType::Validation,
                    "formatting" => DependencyType::Formatting,
                    _ => DependencyType::Generation,
                };

                if let (Some(&src_idx), Some(&tgt_idx)) =
                    (self.node_map.get(&src_col), self.node_map.get(&tgt_col))
                {
                    self.graph.add_edge(
                        src_idx,
                        tgt_idx,
                        DependencyEdge {
                            dep_type,
                            edge_id,
                        },
                    );
                }
            }
        }

        // Step 3: Fallback — if graph_edges is empty, seed from columns.depends_on
        if self.graph.edge_count() == 0 {
            self.seed_from_column_depends_on().await?;
        }

        // Step 4: Validate
        self.validate().await?;

        Ok(())
    }

    /// Fallback: seed graph_edges from the legacy columns.depends_on JSON array.
    async fn seed_from_column_depends_on(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.connect()?;

        let mut rows = conn
            .query(
                "SELECT id, depends_on FROM columns
                 WHERE grid_id = ?1 AND depends_on IS NOT NULL AND depends_on != '[]'",
                params![&self.grid_id],
            )
            .await?;

        while let Some(row) = rows.next().await? {
            let col_id: String = row.get(0)?;
            let depends_on_json: String = row.get(1)?;

            let depends_on: Vec<String> =
                serde_json::from_str(&depends_on_json).unwrap_or_default();

            for dep_col_id in &depends_on {
                let edge_id = Uuid::new_v4().to_string();

                // Insert into graph_edges
                conn.execute(
                    "INSERT OR IGNORE INTO graph_edges (id, source_column_id, target_column_id, grid_id, dep_type)
                     VALUES (?1, ?2, ?3, ?4, 'generation')",
                    params![&edge_id, dep_col_id, &col_id, &self.grid_id],
                )
                .await?;

                // Add to in-memory graph
                if let (Some(&src_idx), Some(&tgt_idx)) =
                    (self.node_map.get(dep_col_id), self.node_map.get(&col_id))
                {
                    self.graph.add_edge(
                        src_idx,
                        tgt_idx,
                        DependencyEdge {
                            dep_type: DependencyType::Generation,
                            edge_id,
                        },
                    );
                }
            }
        }

        Ok(())
    }

    /// Validate the graph is a DAG. Sets self.is_valid_dag.
    pub async fn validate(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.is_valid_dag = !is_cyclic_directed(&self.graph);
        Ok(())
    }
}

/// Simple prompt hash for change detection.
fn hash_prompt(prompt: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut s = DefaultHasher::new();
    prompt.hash(&mut s);
    format!("{:x}", s.finish())
}
```

### 4b. Parse @Column from User Prompt

Used when the Planner outputs `depends_on` relationships — these are injected into the graph.

```rust
// src-tauri/src/graph/parse.rs

use regex::Regex;

/// Extract @Column references from a generation prompt string.
/// Returns a list of column names referenced with @ syntax.
pub fn parse_column_references(prompt: &str) -> Vec<String> {
    let re = Regex::new(r"@(\w[\w\s]*)").unwrap();
    re.captures_iter(prompt)
        .map(|cap| cap[1].trim().to_string())
        .collect()
}

/// Given a parsed prompt and the dependency graph, add new edges for
/// column dependencies the Planner identified.
///
/// Called after the Planner agent produces a plan with `depends_on` fields.
pub async fn add_planned_dependencies(
    graph: &mut DependencyGraph,
    target_column_id: &str,
    source_column_names: &[String],  // @Column names from prompt
) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let conn = graph.db.connect()?;
    let mut added_edges = Vec::new();

    // Resolve column names to column IDs for this grid
    for src_name in source_column_names {
        let mut rows = conn
            .query(
                "SELECT id FROM columns WHERE grid_id = ?1 AND name = ?2",
                libsql::params![&graph.grid_id, src_name],
            )
            .await?;

        if let Some(row) = rows.next().await? {
            let src_col_id: String = row.get(0)?;
            let edge_id = Uuid::new_v4().to_string();

            // Persist
            conn.execute(
                "INSERT OR IGNORE INTO graph_edges (id, source_column_id, target_column_id, grid_id, dep_type)
                 VALUES (?1, ?2, ?3, ?4, 'generation')",
                libsql::params![&edge_id, &src_col_id, target_column_id, &graph.grid_id],
            )
            .await?;

            // In-memory
            if let (Some(&src_idx), Some(&tgt_idx)) =
                (graph.node_map.get(&src_col_id), graph.node_map.get(target_column_id))
            {
                graph.graph.add_edge(
                    src_idx,
                    tgt_idx,
                    DependencyEdge {
                        dep_type: DependencyType::Generation,
                        edge_id: edge_id.clone(),
                    },
                );
                added_edges.push(edge_id);
            }
        }
    }

    // Revalidate after adding edges
    graph.validate().await?;

    Ok(added_edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_column_references() {
        let prompt = "Based on @Industry generate @CompanyName and @Estimated Budget";
        let refs = parse_column_references(prompt);
        assert_eq!(refs, vec!["Industry", "CompanyName", "Estimated Budget"]);
    }

    #[test]
    fn test_no_references() {
        let prompt = "Generate 50 random company names";
        let refs = parse_column_references(prompt);
        assert!(refs.is_empty());
    }

    #[test]
    fn test_curly_braced_references() {
        // Planner-style templates: {Industry}, {CompanyName}
        let prompt = "Based on the company {CompanyName} in industry {Industry}, estimate budget";
        let refs = parse_column_references(prompt);
        // @-style references only; template vars are handled separately
        assert!(refs.is_empty());
    }
}
```

---

## 5. Topological Sort (Kahn's) for Execution Order

Used by the Batch Executor to determine which columns to generate first. Replaces the current manual `dependency_order` vector in `SubAgentTask`.

```rust
// src-tauri/src/graph/toposort.rs

use super::*;
use petgraph::algo::toposort as pg_toposort;

/// Errors that can occur during topological sort.
#[derive(Debug, thiserror::Error)]
pub enum TopoError {
    #[error("Graph contains a cycle — topological sort is impossible")]
    CycleDetected(Vec<String>),  // nodes in the cycle

    #[error("Graph error: {0}")]
    GraphError(String),
}

impl DependencyGraph {
    /// Returns column IDs in topological order (Kahn's algorithm via petgraph).
    ///
    /// Columns with no dependencies come first. Columns that depend on earlier
    /// columns come later. Used by the Batch Executor to determine per-row
    /// execution order.
    ///
    /// # Errors
    /// Returns `TopoError::CycleDetected` if the graph has a cycle.
    pub fn topological_order(&self) -> Result<Vec<String>, TopoError> {
        let sorted = pg_toposort(&self.graph, None).map_err(|cycle_node| {
            // petgraph returns the first node in the cycle — extract the full cycle
            let cycle = self.extract_cycle(cycle_node.node_id());
            TopoError::CycleDetected(
                cycle
                    .iter()
                    .filter_map(|ni| self.graph.node_weight(*ni))
                    .map(|n| n.column_name.clone())
                    .collect(),
            )
        })?;

        Ok(sorted
            .iter()
            .filter_map(|ni| self.graph.node_weight(*ni))
            .map(|n| n.column_id.clone())
            .collect())
    }

    /// Get execution batches (independent columns that can run concurrently).
    ///
    /// Level 0: columns with no dependencies → all can run in parallel
    /// Level 1: columns whose dependencies are all in level 0 → all can run in parallel
    /// etc.
    pub fn execution_batches(&self) -> Result<Vec<Vec<String>>, TopoError> {
        let topo_order = self.topological_order()?;
        if topo_order.is_empty() {
            return Ok(vec![]);
        }

        let mut batches: Vec<Vec<String>> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for col_id in &topo_order {
            let deps = self.direct_dependencies(col_id);
            let all_deps_seen = deps.iter().all(|d| seen.contains(d));

            if all_deps_seen {
                // Can go in the current batch
                match batches.last_mut() {
                    Some(last) => last.push(col_id.clone()),
                    None => batches.push(vec![col_id.clone()]),
                }
            } else {
                // New batch
                batches.push(vec![col_id.clone()]);
            }
            seen.insert(col_id.clone());
        }

        Ok(batches)
    }

    /// Extract the cycle that a node participates in, using DFS backtracking.
    fn extract_cycle(&self, start: NodeIndex) -> Vec<NodeIndex> {
        let mut visited = HashSet::new();
        let mut path = Vec::new();
        let mut cycle = Vec::new();

        self.dfs_cycle(start, start, &mut visited, &mut path, &mut cycle);
        cycle
    }

    fn dfs_cycle(
        &self,
        current: NodeIndex,
        target: NodeIndex,
        visited: &mut HashSet<NodeIndex>,
        path: &mut Vec<NodeIndex>,
        cycle: &mut Vec<NodeIndex>,
    ) -> bool {
        if !visited.insert(current) {
            return false;
        }
        path.push(current);

        for neighbor in self.graph.neighbors_directed(current, petgraph::Direction::Outgoing) {
            if neighbor == target {
                // Found the cycle
                cycle.extend(path.iter().copied());
                cycle.push(target);
                return true;
            }
            if self.dfs_cycle(neighbor, target, visited, path, cycle) {
                return true;
            }
        }

        path.pop();
        false
    }
}
```

---

## 6. Cycle Detection (Tarjan's via petgraph)

Uses `petgraph::algo::is_cyclic_directed` which implements Tarjan's SCC algorithm internally. Also exposes a detailed cycle report.

```rust
// src-tauri/src/graph/cycle.rs

use super::*;

/// Detailed cycle detection result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CycleReport {
    pub has_cycle: bool,
    /// Column names that form cycles (if any)
    pub cycle_nodes: Vec<String>,
    /// Human-readable description
    pub description: String,
}

impl DependencyGraph {
    /// Run full cycle detection (Tarjan's SCC) and produce a report.
    /// Called before any mutation to the graph, and after adding new edges.
    pub fn detect_cycles(&self) -> CycleReport {
        if !is_cyclic_directed(&self.graph) {
            return CycleReport {
                has_cycle: false,
                cycle_nodes: vec![],
                description: "Graph is a valid DAG — no cycles detected.".into(),
            };
        }

        // Find strongly connected components (Tarjan's)
        let sccs = petgraph::algo::tarjan_scc(&self.graph);

        // Extract non-trivial SCCs (cycles of 2+ nodes)
        let mut cycle_nodes = Vec::new();
        for scc in &sccs {
            if scc.len() >= 2 {
                for ni in scc {
                    if let Some(node) = self.graph.node_weight(*ni) {
                        cycle_nodes.push(node.column_name.clone());
                    }
                }
            }
        }

        // Self-loops (node depends on itself)
        for ni in self.graph.node_indices() {
            if self.graph.contains_edge(ni, ni) {
                if let Some(node) = self.graph.node_weight(ni) {
                    if !cycle_nodes.contains(&node.column_name) {
                        cycle_nodes.push(node.column_name.clone());
                    }
                }
            }
        }

        let description = if !cycle_nodes.is_empty() {
            format!(
                "Cycle detected involving columns: {}. Remove or break the dependency loop.",
                cycle_nodes.join(" → ")
            )
        } else {
            "Cycle detected but could not identify specific nodes.".into()
        };

        CycleReport {
            has_cycle: true,
            cycle_nodes,
            description,
        }
    }

    /// Check if adding an edge would create a cycle. Returns true if safe to add.
    pub fn would_create_cycle(&self, from: &str, to: &str) -> bool {
        let Some(&from_idx) = self.node_map.get(from) else { return false };
        let Some(&to_idx) = self.node_map.get(to) else { return false };

        // If there's already a path from `to` back to `from`, adding
        // `from → to` would create a cycle.
        has_path_connecting(&self.graph, to_idx, from_idx, None)
    }
}
```

---

## 7. Stale Cascade: BFS from Changed Cell → Mark Downstream Stale

Replaces P1-3's `find_dependent_cells` / `cascade_stale` (which used `json_each()` on `parent_cell_ids`). Now uses the formal `DependencyGraph` + BFS traversal.

```rust
// src-tauri/src/graph/cascade.rs

use super::*;
use libsql::params;

/// Result of a stale cascade operation.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CascadeResult {
    /// Number of cells marked stale.
    pub cells_marked_stale: usize,
    /// Number of columns affected.
    pub columns_affected: usize,
    /// Depth of the cascade (max BFS level).
    pub cascade_depth: usize,
    /// Column IDs that were affected (in BFS order).
    pub affected_columns: Vec<String>,
    /// Cell IDs that were marked stale.
    pub affected_cell_ids: Vec<String>,
}

impl DependencyGraph {
    /// Propagate staleness: given a changed column, find all downstream
    /// (transitive dependents) columns via BFS, then mark all cells in those
    /// columns as `stale`.
    ///
    /// This is the core stale cascade — called when:
    ///   - A user edits a cell (human_edit)
    ///   - AI regenerates a cell
    ///   - A column's generation prompt changes
    pub async fn propagate_stale(
        &self,
        changed_column_id: &str,
    ) -> Result<CascadeResult, Box<dyn std::error::Error + Send + Sync>> {
        // BFS to find all transitively downstream columns
        let downstream = self.bfs_downstream(changed_column_id);
        if downstream.is_empty() {
            return Ok(CascadeResult::default());
        }

        let conn = self.db.connect()?;
        let mut total_cells_marked = 0usize;
        let mut all_affected_cells = Vec::new();
        let mut cascade_depth = 0usize;

        // Process in BFS level order for accurate depth tracking
        let levels = self.bfs_downstream_with_levels(changed_column_id);
        cascade_depth = levels.len();

        for (level, col_ids) in levels.iter().enumerate() {
            for col_id in col_ids {
                // Mark all non-empty, non-error cells in this column as stale
                // Only mark cells that are ai_done or human_edit (not already stale, error, or generating)
                let affected = conn
                    .execute(
                        "UPDATE cells SET status = 'stale', updated_at = datetime('now')
                         WHERE column_id = ?1
                           AND grid_id = ?2
                           AND status IN ('ai_done', 'human_edit', 'stale')",
                        params![col_id, &self.grid_id],
                    )
                    .await?;

                total_cells_marked += affected as usize;

                // Collect cell IDs for the result
                let mut rows = conn
                    .query(
                        "SELECT id FROM cells
                         WHERE column_id = ?1 AND grid_id = ?2 AND status = 'stale'",
                        params![col_id, &self.grid_id],
                    )
                    .await?;

                while let Some(row) = rows.next().await? {
                    let cell_id: String = row.get(0)?;
                    all_affected_cells.push(cell_id);
                }
            }
        }

        let affected_columns: Vec<String> = levels.iter().flatten().cloned().collect();

        Ok(CascadeResult {
            cells_marked_stale: total_cells_marked,
            columns_affected: affected_columns.len(),
            cascade_depth,
            affected_columns,
            affected_cell_ids: all_affected_cells,
        })
    }

    /// BFS: find all columns downstream of `source_column_id` (transitive dependents).
    pub fn bfs_downstream(&self, source_column_id: &str) -> Vec<String> {
        let levels = self.bfs_downstream_with_levels(source_column_id);
        levels.iter().flatten().cloned().collect()
    }

    /// BFS with level tracking. Returns Vec<Vec<column_id>> where each inner Vec
    /// represents one BFS level of dependent columns.
    fn bfs_downstream_with_levels(&self, source_column_id: &str) -> Vec<Vec<String>> {
        let Some(&start_idx) = self.node_map.get(source_column_id) else {
            return vec![];
        };

        let mut levels: Vec<Vec<String>> = Vec::new();
        let mut visited: HashSet<NodeIndex> = HashSet::new();
        let mut frontier: VecDeque<NodeIndex> = VecDeque::new();

        visited.insert(start_idx);
        frontier.push_back(start_idx); // include source for traversal start

        while !frontier.is_empty() {
            let level_size = frontier.len();
            let mut current_level = Vec::new();

            for _ in 0..level_size {
                let current = frontier.pop_front().unwrap();

                for neighbor in
                    self.graph.neighbors_directed(current, petgraph::Direction::Outgoing)
                {
                    if visited.insert(neighbor) {
                        if let Some(node) = self.graph.node_weight(neighbor) {
                            current_level.push(node.column_id.clone());
                        }
                        frontier.push_back(neighbor);
                    }
                }
            }

            if !current_level.is_empty() {
                levels.push(current_level);
            }
        }

        levels
    }

    /// BFS upstream: find all columns this column depends on (transitive).
    pub fn bfs_upstream(&self, target_column_id: &str) -> Vec<String> {
        let Some(&start_idx) = self.node_map.get(target_column_id) else {
            return vec![];
        };

        let mut result = Vec::new();
        let mut visited: HashSet<NodeIndex> = HashSet::new();
        let mut frontier: VecDeque<NodeIndex> = VecDeque::new();

        visited.insert(start_idx);
        frontier.push_back(start_idx);

        while let Some(current) = frontier.pop_front() {
            for neighbor in
                self.graph.neighbors_directed(current, petgraph::Direction::Incoming)
            {
                if visited.insert(neighbor) {
                    if let Some(node) = self.graph.node_weight(neighbor) {
                        result.push(node.column_id.clone());
                    }
                    frontier.push_back(neighbor);
                }
            }
        }

        result
    }
}
```

---

## 8. Cascade Regeneration: Topological Order Re-execution

When a stale cascade is triggered, the user can regenerate all stale cells. This re-executes dependent columns in topological order so each cell has its dependency values available.

```rust
// src-tauri/src/graph/regenerate.rs

use super::*;
use libsql::params;

/// Plan for regenerating stale cells.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegenerationPlan {
    /// Columns to regenerate, in topological order.
    pub columns: Vec<RegenerationColumn>,
    /// Total cells to regenerate.
    pub total_stale_cells: usize,
    /// Estimated token cost.
    pub estimated_tokens: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegenerationColumn {
    pub column_id: String,
    pub column_name: String,
    /// Cells in this column that are stale (with row_index → cell_id mapping).
    pub stale_cells: Vec<StaleCellInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaleCellInfo {
    pub cell_id: String,
    pub row_index: i64,
}

impl DependencyGraph {
    /// Build a regeneration plan for all stale cells across all columns.
    /// Returns columns in topological order so dependencies are satisfied.
    pub async fn build_regeneration_plan(
        &self,
    ) -> Result<RegenerationPlan, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.connect()?;

        // Find all columns that have stale cells
        let mut rows = conn
            .query(
                "SELECT DISTINCT column_id
                 FROM cells
                 WHERE grid_id = ?1 AND status = 'stale'",
                params![&self.grid_id],
            )
            .await?;

        let mut stale_column_ids = Vec::new();
        while let Some(row) = rows.next().await? {
            stale_column_ids.push(row.get::<String>(0)?);
        }

        if stale_column_ids.is_empty() {
            return Ok(RegenerationPlan {
                columns: vec![],
                total_stale_cells: 0,
                estimated_tokens: 0,
            });
        }

        // Sort stale columns in topological order (dependencies first)
        let topo_order = self.topological_order().unwrap_or_else(|_| {
            // If cycle exists, fall back to alphabetical
            let mut ids = stale_column_ids.clone();
            ids.sort();
            ids
        });

        // Filter to only stale columns, preserving topological order
        let ordered_stale: Vec<String> = topo_order
            .iter()
            .filter(|id| stale_column_ids.contains(id))
            .cloned()
            .collect();

        let mut columns = Vec::new();
        let mut total_stale_cells = 0usize;

        for col_id in &ordered_stale {
            let mut rows = conn
                .query(
                    "SELECT id, row_index FROM cells
                     WHERE column_id = ?1 AND grid_id = ?2 AND status = 'stale'
                     ORDER BY row_index",
                    params![col_id, &self.grid_id],
                )
                .await?;

            let mut stale_cells = Vec::new();
            while let Some(row) = rows.next().await? {
                stale_cells.push(StaleCellInfo {
                    cell_id: row.get(0)?,
                    row_index: row.get(1)?,
                });
            }

            total_stale_cells += stale_cells.len();

            let col_name = self
                .get_node(col_id)
                .map(|n| n.column_name.clone())
                .unwrap_or_else(|| col_id.clone());

            columns.push(RegenerationColumn {
                column_id: col_id.clone(),
                column_name: col_name,
                stale_cells,
            });
        }

        // Rough token estimate: ~50 tokens per cell (prompt + response)
        let estimated_tokens = total_stale_cells * 50;

        Ok(RegenerationPlan {
            columns,
            total_stale_cells,
            estimated_tokens,
        })
    }

    /// After regenerating stale cells, clear their stale status.
    /// Called by the Batch Executor after successful re-generation.
    pub async fn clear_stale_status(
        &self,
        cell_ids: &[String],
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if cell_ids.is_empty() {
            return Ok(());
        }

        let conn = self.db.connect()?;

        for cell_id in cell_ids {
            conn.execute(
                "UPDATE cells SET status = 'ai_done', updated_at = datetime('now')
                 WHERE id = ?1 AND status = 'stale'",
                params![cell_id],
            )
            .await?;
        }

        Ok(())
    }
}
```

---

## 9. Tauri Commands

All graph operations exposed to the frontend via Tauri IPC commands.

```rust
// src-tauri/src/commands/graph_commands.rs

use tauri::State;
use serde::{Deserialize, Serialize};
use crate::graph::{
    DependencyGraph, CascadeResult, CycleReport, RegenerationPlan,
    TopoError, DependencyType,
};
use crate::AppState;

// ---------------------------------------------------------------------------
// Command Inputs
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
pub struct AddDependencyInput {
    pub grid_id: String,
    pub source_column_id: String,
    pub target_column_id: String,
    pub dep_type: Option<String>, // "generation" | "validation" | "formatting"
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RemoveDependencyInput {
    pub grid_id: String,
    pub edge_id: String,
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Build (or rebuild) the dependency graph for a grid from the database.
#[tauri::command]
pub async fn build_dependency_graph(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<GraphSummary, String> {
    let db = state.db.lock().await.clone();
    let mut graph = DependencyGraph::new(grid_id.clone(), db);
    graph.build_from_database().await.map_err(|e| e.to_string())?;

    let summary = GraphSummary {
        grid_id,
        node_count: graph.node_count(),
        edge_count: graph.edge_count(),
        is_valid_dag: graph.is_valid_dag,
        cycle_report: if graph.is_valid_dag { None } else {
            Some(graph.detect_cycles())
        },
    };

    // Store in app state for subsequent calls
    state.set_graph(graph).await;

    Ok(summary)
}

/// Get all direct dependencies and dependents for a column.
#[tauri::command]
pub async fn get_cell_dependencies(
    state: State<'_, AppState>,
    grid_id: String,
    column_id: String,
) -> Result<ColumnDependencies, String> {
    let graph = state.get_graph(&grid_id).await
        .ok_or("Graph not built for this grid. Call build_dependency_graph first.")?;

    Ok(ColumnDependencies {
        depends_on: graph.direct_dependencies(&column_id),
        dependents: graph.direct_dependents(&column_id),
        all_upstream: graph.bfs_upstream(&column_id),
        all_downstream: graph.bfs_downstream(&column_id),
    })
}

/// Check whether the graph has cycles. Returns a detailed report.
#[tauri::command]
pub async fn detect_cycle(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<CycleReport, String> {
    let graph = state.get_graph(&grid_id).await
        .ok_or("Graph not built. Call build_dependency_graph first.")?;

    Ok(graph.detect_cycles())
}

/// Propagate stale status from a changed column to all downstream columns.
#[tauri::command]
pub async fn propagate_stale(
    state: State<'_, AppState>,
    grid_id: String,
    changed_column_id: String,
) -> Result<CascadeResult, String> {
    let graph = state.get_graph(&grid_id).await
        .ok_or("Graph not built. Call build_dependency_graph first.")?;

    graph.propagate_stale(&changed_column_id).await
        .map_err(|e| e.to_string())
}

/// Build and execute a regeneration plan for all stale cells.
/// Returns the plan (the frontend triggers Batch Executor with it).
#[tauri::command]
pub async fn regenerate_chain(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<RegenerationPlan, String> {
    let graph = state.get_graph(&grid_id).await
        .ok_or("Graph not built. Call build_dependency_graph first.")?;

    graph.build_regeneration_plan().await
        .map_err(|e| e.to_string())
}

/// Get topological execution order for all columns.
#[tauri::command]
pub async fn get_execution_order(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<Vec<String>, String> {
    let graph = state.get_graph(&grid_id).await
        .ok_or("Graph not built. Call build_dependency_graph first.")?;

    graph.topological_order()
        .map_err(|e| e.to_string())
}

/// Add a dependency edge between two columns.
#[tauri::command]
pub async fn add_dependency_edge(
    state: State<'_, AppState>,
    input: AddDependencyInput,
) -> Result<AddDependencyResult, String> {
    let mut graph = state.get_graph_mut(&input.grid_id).await
        .ok_or("Graph not built.")?;

    // Cycle guard
    if graph.would_create_cycle(&input.source_column_id, &input.target_column_id) {
        return Err("Adding this edge would create a cycle.".into());
    }

    let dep_type = match input.dep_type.as_deref() {
        Some("validation") => DependencyType::Validation,
        Some("formatting") => DependencyType::Formatting,
        _ => DependencyType::Generation,
    };

    let edge_id = Uuid::new_v4().to_string();
    let conn = graph.db.connect().map_err(|e| e.to_string())?;

    conn.execute(
        "INSERT INTO graph_edges (id, source_column_id, target_column_id, grid_id, dep_type)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![&edge_id, &input.source_column_id, &input.target_column_id, &input.grid_id, &dep_type.to_string()],
    )
    .await
    .map_err(|e| e.to_string())?;

    // Add to in-memory graph
    if let (Some(&src), Some(&tgt)) = (
        graph.node_map.get(&input.source_column_id),
        graph.node_map.get(&input.target_column_id),
    ) {
        graph.graph.add_edge(src, tgt, DependencyEdge {
            dep_type,
            edge_id: edge_id.clone(),
        });
    }

    graph.validate().await.map_err(|e| e.to_string())?;

    Ok(AddDependencyResult {
        edge_id,
        is_valid_dag: graph.is_valid_dag,
    })
}

/// Remove a dependency edge.
#[tauri::command]
pub async fn remove_dependency_edge(
    state: State<'_, AppState>,
    input: RemoveDependencyInput,
) -> Result<(), String> {
    let graph = state.get_graph_mut(&input.grid_id).await
        .ok_or("Graph not built.")?;

    let conn = graph.db.connect().map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM graph_edges WHERE id = ?1",
        params![&input.edge_id],
    )
    .await
    .map_err(|e| e.to_string())?;

    // Remove from in-memory graph — find edge by edge_id
    let edge_indices: Vec<_> = graph
        .graph
        .edge_indices()
        .filter(|ei| {
            graph
                .graph
                .edge_weight(*ei)
                .map(|e| e.edge_id == input.edge_id)
                .unwrap_or(false)
        })
        .collect();

    for ei in edge_indices {
        graph.graph.remove_edge(ei);
    }

    graph.validate().await.map_err(|e| e.to_string())?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Response types
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
pub struct GraphSummary {
    pub grid_id: String,
    pub node_count: usize,
    pub edge_count: usize,
    pub is_valid_dag: bool,
    pub cycle_report: Option<CycleReport>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ColumnDependencies {
    pub depends_on: Vec<String>,
    pub dependents: Vec<String>,
    pub all_upstream: Vec<String>,
    pub all_downstream: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AddDependencyResult {
    pub edge_id: String,
    pub is_valid_dag: bool,
}
```

### Register commands in main.rs

```rust
// In src-tauri/src/main.rs or lib.rs

use crate::commands::graph_commands::{
    build_dependency_graph, get_cell_dependencies, detect_cycle,
    propagate_stale, regenerate_chain, get_execution_order,
    add_dependency_edge, remove_dependency_edge,
};

// In tauri::Builder::default()
//     .invoke_handler(tauri::generate_handler![
//         // ... existing commands ...
//         build_dependency_graph,
//         get_cell_dependencies,
//         detect_cycle,
//         propagate_stale,
//         regenerate_chain,
//         get_execution_order,
//         add_dependency_edge,
//         remove_dependency_edge,
//     ])
```

---

## 10. Integration Hooks into P1-3 Status Tracking

The graph module integrates with P1-3's cell status system at these touchpoints:

### 10a. After Cell Edit → Trigger Stale Cascade

When a cell transitions to `human_edit` (P1-3 `transition()`), the graph propagates staleness downstream.

```rust
// In src-tauri/src/cell/transition.rs — or wherever edit is processed

use crate::graph::DependencyGraph;

pub async fn handle_cell_edit(
    graph: &DependencyGraph,
    cell_id: &str,
    column_id: &str,
    new_value: &str,
) -> Result<CascadeResult, Box<dyn std::error::Error + Send + Sync>> {
    // 1. Transition cell status → human_edit (existing P1-3 logic)
    //    transition_cell(cell_id, CellStatus::HumanEdit)?;

    // 2. Propagate staleness through the graph
    let cascade = graph.propagate_stale(column_id).await?;

    // 3. Emit stale cascade event to frontend
    //    app_handle.emit("stale_cascade", &cascade)?;

    Ok(cascade)
}
```

### 10b. After AI Generation Completes → Record parent_cell_ids + Check Stale

After the Batch Executor generates a cell, record its dependencies AND trigger cascade if existing cells become stale.

```rust
// In src-tauri/src/batch/executor.rs — after persisting a cell

use crate::graph::DependencyGraph;

pub async fn on_cell_generated(
    graph: &DependencyGraph,
    grid_id: &str,
    cell_id: &str,
    column_id: &str,
    row_index: i64,
    dep_column_ids: &[String],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let conn = graph.db.connect()?;

    // 1. Find parent cell IDs for this cell's dependencies at the same row
    let mut parent_ids = Vec::new();
    for dep_col in dep_column_ids {
        let mut rows = conn
            .query(
                "SELECT id FROM cells
                 WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3
                 AND status IN ('ai_done', 'human_edit')",
                params![grid_id, row_index, dep_col],
            )
            .await?;
        if let Some(row) = rows.next().await? {
            parent_ids.push(row.get::<String>(0)?);
        }
    }

    // 2. Persist parent_cell_ids (existing P1-3 logic)
    let parent_json = serde_json::to_string(&parent_ids).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "UPDATE cells SET parent_cell_ids = ?1 WHERE id = ?2",
        params![&parent_json, cell_id],
    )
    .await?;

    Ok(())
}
```

### 10c. Status Change → Graph Revalidation

When a column's generation prompt changes, re-validate the graph for that node.

```rust
impl DependencyGraph {
    /// Update node metadata after a column's prompt changes.
    /// Called from column edit handler.
    pub async fn update_node_prompt(
        &mut self,
        column_id: &str,
        new_prompt: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let new_hash = hash_prompt(new_prompt);
        let Some(&idx) = self.node_map.get(column_id) else {
            return Ok(false);
        };

        let changed = if let Some(node) = self.graph.node_weight_mut(idx) {
            let old_hash = node.prompt_hash.clone();
            node.prompt_hash = new_hash;
            old_hash != node.prompt_hash
        } else {
            false
        };

        Ok(changed)
    }
}
```

### 10d. State Management in AppState

```rust
// src-tauri/src/state.rs — add to AppState

use crate::graph::DependencyGraph;
use std::collections::HashMap;
use tokio::sync::RwLock;

pub struct AppState {
    // ... existing fields ...
    pub db: Arc<Mutex<libsql::Database>>,

    /// Per-grid dependency graphs. Built on demand and cached.
    pub graphs: RwLock<HashMap<String, DependencyGraph>>,
}

impl AppState {
    pub async fn get_graph(&self, grid_id: &str) -> Option<DependencyGraph> {
        // Note: DependencyGraph wraps a Database connection.
        // For multi-call scenarios, consider borrowing or cloning.
        self.graphs.read().await.get(grid_id).cloned()
    }

    pub async fn get_graph_mut(&self, grid_id: &str) -> Option<DependencyGraph> {
        self.graphs.read().await.get(grid_id).cloned()
    }

    pub async fn set_graph(&self, graph: DependencyGraph) {
        self.graphs.write().await.insert(graph.grid_id.clone(), graph);
    }
}
```

---

## 11. Complete Module: src-tauri/src/graph.rs

Below is the full module file, combining all sections above into a single copy-pasteable Rust source. Adjust imports and paths to match your crate layout.

```rust
// src-tauri/src/graph/mod.rs
//
// P5-1: Dependency Graph + Stale Cell Cascade
// Formal petgraph-backed DAG for column dependency tracking in hagrid.

pub mod edge;
pub mod build;
pub mod parse;
pub mod toposort;
pub mod cycle;
pub mod cascade;
pub mod regenerate;

pub use edge::{GraphEdgeRecord, DependencyType};
pub use build::*;
pub use parse::*;
pub use toposort::*;
pub use cycle::{CycleReport};
pub use cascade::{CascadeResult};
pub use regenerate::{RegenerationPlan, RegenerationColumn, StaleCellInfo};

use libsql::Database;
use petgraph::stable_graph::StableGraph;
use petgraph::graph::NodeIndex;
use petgraph::algo::{has_path_connecting, is_cyclic_directed};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

// ---------------------------------------------------------------------------
// Node & Edge types for petgraph
// ---------------------------------------------------------------------------

/// A node in the dependency graph represents a column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CellNode {
    pub column_id: String,
    pub column_name: String,
    pub col_type: String,
    pub prompt_hash: String,
    pub has_errors: bool,
    pub filled_cells: usize,
    pub total_cells: usize,
}

/// Directed edge: source_column → target_column means
/// target_column's generation depends on source_column's value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyEdge {
    pub dep_type: DependencyType,
    pub edge_id: String,
}

// ---------------------------------------------------------------------------
// DependencyGraph
// ---------------------------------------------------------------------------

pub struct DependencyGraph {
    pub graph: StableGraph<CellNode, DependencyEdge>,
    pub node_map: HashMap<String, NodeIndex>,
    pub grid_id: String,
    pub is_valid_dag: bool,
    pub db: Database,
}

impl DependencyGraph {
    pub fn new(grid_id: String, db: Database) -> Self {
        Self {
            graph: StableGraph::new(),
            node_map: HashMap::new(),
            grid_id,
            is_valid_dag: true,
            db,
        }
    }

    pub fn node_count(&self) -> usize { self.graph.node_count() }
    pub fn edge_count(&self) -> usize { self.graph.edge_count() }

    pub fn get_node(&self, column_id: &str) -> Option<&CellNode> {
        self.node_map
            .get(column_id)
            .and_then(|&idx| self.graph.node_weight(idx))
    }

    pub fn direct_dependents(&self, column_id: &str) -> Vec<String> {
        let Some(&src_idx) = self.node_map.get(column_id) else { return vec![]; };
        self.graph
            .neighbors_directed(src_idx, petgraph::Direction::Outgoing)
            .filter_map(|ni| self.graph.node_weight(ni))
            .map(|n| n.column_id.clone())
            .collect()
    }

    pub fn direct_dependencies(&self, column_id: &str) -> Vec<String> {
        let Some(&tgt_idx) = self.node_map.get(column_id) else { return vec![]; };
        self.graph
            .neighbors_directed(tgt_idx, petgraph::Direction::Incoming)
            .filter_map(|ni| self.graph.node_weight(ni))
            .map(|n| n.column_id.clone())
            .collect()
    }
}

/// Simple prompt hash for change detection.
pub(crate) fn hash_prompt(prompt: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut s = DefaultHasher::new();
    prompt.hash(&mut s);
    format!("{:x}", s.finish())
}

impl Clone for DependencyGraph {
    fn clone(&self) -> Self {
        Self {
            graph: self.graph.clone(),
            node_map: self.node_map.clone(),
            grid_id: self.grid_id.clone(),
            is_valid_dag: self.is_valid_dag,
            db: self.db.clone(),
        }
    }
}
```

---

## Cargo.toml Dependencies

Add to `src-tauri/Cargo.toml`:

```toml
[dependencies]
petgraph = "0.6"
regex = "1"
thiserror = "1"
uuid = { version = "1", features = ["v4"] }
```

---

## File Layout

```
src-tauri/src/
├── graph/
│   ├── mod.rs          ← DependencyGraph struct + imports
│   ├── edge.rs         ← GraphEdgeRecord, DependencyType
│   ├── build.rs        ← build_from_database, seed from columns.depends_on
│   ├── parse.rs        ← parse_column_references, add_planned_dependencies
│   ├── toposort.rs     ← topological_order, execution_batches, extract_cycle
│   ├── cycle.rs        ← detect_cycles, would_create_cycle
│   ├── cascade.rs      ← propagate_stale, bfs_downstream, bfs_upstream
│   └── regenerate.rs   ← build_regeneration_plan, clear_stale_status
├── commands/
│   └── graph_commands.rs  ← Tauri IPC commands
├── db/
│   └── migrations.rs   ← migrate_graph_edges
├── state.rs            ← AppState with graph cache
└── main.rs             ← register commands
```

---

## Summary

P5-1 replaces hagrid's ad-hoc JSON-array dependency tracking with a **formal `petgraph::StableGraph` DAG**. Key improvements over the P1-3 baseline:

| Capability | P1-3 (Before) | P5-1 (After) |
|---|---|---|
| Dependency storage | `columns.depends_on` JSON array | `graph_edges` table + in-memory petgraph |
| Execution ordering | Manual `dependency_order` vec | Kahn's topological sort + execution batches |
| Cycle detection | None (manual recursion risk) | Tarjan's SCC via petgraph + `would_create_cycle` guard |
| Stale cascade | `json_each()` BFS on `parent_cell_ids` | BFS over petgraph graph with level tracking |
| Cascade depth | Crude heuristic | Accurate BFS level count |
| Regeneration order | None (ad-hoc) | Topological order plan with per-column stale cells |
| Edge metadata | None | `dep_type` (generation/validation/formatting) + UUID |
| @Column parsing | Implicit in Planner | `parse_column_references` + `add_planned_dependencies` |
