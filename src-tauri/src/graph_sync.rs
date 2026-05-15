//! Column dependency stale propagation + cycle detection (P5-1).

use std::collections::{HashMap, HashSet, VecDeque};

use libsql::params;
use libsql::Connection;
use petgraph::algo::is_cyclic_directed;
use petgraph::graph::DiGraph;

use crate::error::AppError;

/// After `source_column_id` changes at `row_index`, mark all downstream dependent cells stale.
pub async fn mark_dependents_stale(
    conn: &Connection,
    grid_id: &str,
    row_index: i64,
    source_column_id: &str,
) -> Result<(), AppError> {
    let mut rows = conn
        .query(
            "SELECT id, depends_on FROM columns WHERE grid_id = ?1",
            params![grid_id.to_string()],
        )
        .await?;

    let mut dependents_by_source: HashMap<String, Vec<String>> = HashMap::new();
    while let Some(row) = rows.next().await? {
        let col_id: String = row.get(0)?;
        let dep_json: String = row.get(1)?;
        let deps: Vec<String> = serde_json::from_str(&dep_json).unwrap_or_default();
        for dep in deps {
            if dep != col_id {
                dependents_by_source
                    .entry(dep)
                    .or_default()
                    .push(col_id.clone());
            }
        }
    }

    let mut downstream: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    queue.push_back(source_column_id.to_string());
    seen.insert(source_column_id.to_string());

    while let Some(current) = queue.pop_front() {
        if let Some(children) = dependents_by_source.get(&current) {
            for child in children {
                if seen.insert(child.clone()) {
                    downstream.push(child.clone());
                    queue.push_back(child.clone());
                }
            }
        }
    }

    for dep_col in downstream {
        conn.execute(
            "UPDATE cells SET status = 'stale', updated_at = datetime('now') \
             WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3 \
               AND status IN ('ai_done', 'human_edit')",
            params![grid_id.to_string(), row_index, dep_col],
        )
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod stale_tests {
    use super::*;

    #[test]
    fn transitive_dependents_are_discovered_without_cycles() {
        let mut dependents_by_source: HashMap<String, Vec<String>> = HashMap::new();
        dependents_by_source.insert("a".into(), vec!["b".into(), "c".into()]);
        dependents_by_source.insert("b".into(), vec!["d".into()]);
        dependents_by_source.insert("d".into(), vec!["e".into()]);

        let mut downstream: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        queue.push_back("a".to_string());
        seen.insert("a".to_string());

        while let Some(current) = queue.pop_front() {
            if let Some(children) = dependents_by_source.get(&current) {
                for child in children {
                    if seen.insert(child.clone()) {
                        downstream.push(child.clone());
                        queue.push_back(child.clone());
                    }
                }
            }
        }

        assert_eq!(downstream, vec!["b", "c", "d", "e"]);
    }
}

/// Rebuild `graph_edges` from `columns.depends_on` (column ids in JSON array).
pub async fn sync_graph_edges(conn: &Connection, grid_id: &str) -> Result<(), AppError> {
    conn.execute(
        "DELETE FROM graph_edges WHERE grid_id = ?1",
        params![grid_id.to_string()],
    )
    .await?;

    let mut rows = conn
        .query(
            "SELECT id, depends_on FROM columns WHERE grid_id = ?1",
            params![grid_id.to_string()],
        )
        .await?;

    while let Some(row) = rows.next().await? {
        let from_id: String = row.get(0)?;
        let dep_json: String = row.get(1)?;
        let deps: Vec<String> = serde_json::from_str(&dep_json).unwrap_or_default();
        for to_id in deps {
            if to_id == from_id {
                continue;
            }
            let edge_id = format!("{}-{}-{}", grid_id, from_id, to_id);
            conn.execute(
                    "INSERT OR IGNORE INTO graph_edges (id, grid_id, from_column_id, to_column_id, created_at) \
                     VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                    params![
                        edge_id,
                        grid_id.to_string(),
                        from_id.clone(),
                        to_id.clone()
                    ],
                )
                .await?;
        }
    }

    Ok(())
}

/// True if `graph_edges` for this grid contains a directed cycle (P5-1).
pub async fn grid_has_dependency_cycle(conn: &Connection, grid_id: &str) -> Result<bool, AppError> {
    let mut rows = conn
        .query(
            "SELECT from_column_id, to_column_id FROM graph_edges WHERE grid_id = ?1",
            params![grid_id.to_string()],
        )
        .await?;

    let mut g = DiGraph::<(), ()>::new();
    let mut idx: HashMap<String, petgraph::graph::NodeIndex> = HashMap::new();

    while let Some(r) = rows.next().await? {
        let dependent: String = r.get(0)?;
        let prereq: String = r.get(1)?;
        let a = *idx.entry(prereq.clone()).or_insert_with(|| g.add_node(()));
        let b = *idx
            .entry(dependent.clone())
            .or_insert_with(|| g.add_node(()));
        let _ = g.add_edge(a, b, ());
    }

    Ok(is_cyclic_directed(&g))
}

/// Returns an error if the dependency graph has a cycle.
pub async fn ensure_grid_acyclic(conn: &Connection, grid_id: &str) -> Result<(), AppError> {
    if grid_has_dependency_cycle(conn, grid_id).await? {
        return Err(AppError::Validation(
            "Column dependency graph contains a cycle. Adjust depends_on / @ references.".into(),
        ));
    }
    Ok(())
}
