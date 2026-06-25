//! Graph commands (PRD §6.2 module dependency DAG, §6.4 note network). Both are
//! rendered as hand-rolled deterministic SVG on the frontend (no physics lib);
//! the backend only assembles nodes + edges and, for the module DAG, computes a
//! topological layer per node so the frontend can lay it out in columns.

use crate::domain::{Graph, GraphEdge, GraphNode};
use crate::error::Result;
use crate::state::AppState;
use rusqlite::params;
use std::collections::HashMap;
use tauri::State;

/// The note-link network: notes as nodes, wikilink edges between them. A future
/// note client gets the whole graph in one round-trip and lays it out itself.
#[tauri::command]
pub fn note_graph(state: State<AppState>) -> Result<Graph> {
    let g = state.lock()?;
    let conn = &g.conn;

    let mut nstmt =
        conn.prepare("SELECT id, COALESCE(title,'Untitled'), note_type FROM note ORDER BY id")?;
    let nodes: Vec<GraphNode> = nstmt
        .query_map([], |r| {
            let note_type: String = r.get(2)?;
            Ok(GraphNode {
                id: r.get(0)?,
                label: r.get(1)?,
                group: note_type.clone(),
                layer: 0,
                status: note_type,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Edges between two notes (wikilinks and any other note→note link).
    let mut estmt = conn.prepare(
        "SELECT from_note_id, to_entity_id, COALESCE(link_type,'wikilink')
         FROM link WHERE to_entity_type='note'",
    )?;
    let edges: Vec<GraphEdge> = estmt
        .query_map([], |r| {
            Ok(GraphEdge {
                from: r.get(0)?,
                to: r.get(1)?,
                kind: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(Graph { nodes, edges })
}

/// Longest prerequisite chain ending at `id` (= the node's column in the DAG).
/// `guard` breaks cycles: a node already on the current path contributes depth 0
/// rather than recursing forever, so a malformed prereq loop can't hang the call.
fn depth_of(
    id: i64,
    prereqs: &HashMap<i64, Vec<i64>>,
    memo: &mut HashMap<i64, i64>,
    guard: &mut Vec<i64>,
) -> i64 {
    if let Some(&d) = memo.get(&id) {
        return d;
    }
    if guard.contains(&id) {
        return 0;
    }
    guard.push(id);
    let d = prereqs
        .get(&id)
        .map(|ps| {
            ps.iter()
                .map(|p| depth_of(*p, prereqs, memo, guard) + 1)
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    guard.pop();
    memo.insert(id, d);
    d
}

/// The module prerequisite DAG: modules as nodes (grouped by track, with a
/// topological `layer`), prereq edges between them. Edges run prereq → module.
#[tauri::command]
pub fn module_graph(state: State<AppState>, track_id: Option<i64>) -> Result<Graph> {
    let g = state.lock()?;
    let conn = &g.conn;

    // Nodes — optionally scoped to one track, but prereq edges may still point at
    // modules outside it, so we resolve any missing endpoints individually below.
    let (sql, scoped) = match track_id {
        Some(_) => (
            "SELECT m.id, m.name, t.name, m.status FROM module m JOIN track t ON t.id=m.track_id
             WHERE m.track_id=?1 ORDER BY t.sort_order, m.sort_order",
            true,
        ),
        None => (
            "SELECT m.id, m.name, t.name, m.status FROM module m JOIN track t ON t.id=m.track_id
             ORDER BY t.sort_order, m.sort_order",
            false,
        ),
    };
    let mut nstmt = conn.prepare(sql)?;
    let mapper = |r: &rusqlite::Row| -> rusqlite::Result<(i64, String, String, String)> {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    };
    let base: Vec<(i64, String, String, String)> = if scoped {
        nstmt
            .query_map(params![track_id.unwrap()], mapper)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        nstmt
            .query_map([], mapper)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };

    let in_scope: std::collections::HashSet<i64> = base.iter().map(|m| m.0).collect();

    // Edges among the in-scope modules (both endpoints visible).
    let mut estmt = conn.prepare("SELECT module_id, prereq_module_id FROM module_prereq")?;
    let all_edges: Vec<(i64, i64)> = estmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let edges: Vec<GraphEdge> = all_edges
        .iter()
        .filter(|(m, p)| in_scope.contains(m) && in_scope.contains(p))
        .map(|(m, p)| GraphEdge {
            from: *p, // prereq → module
            to: *m,
            kind: "prereq".to_string(),
        })
        .collect();

    // Per-node layer = longest prereq chain, computed over the in-scope edges.
    let mut prereqs: HashMap<i64, Vec<i64>> = HashMap::new();
    for (m, p) in &all_edges {
        if in_scope.contains(m) && in_scope.contains(p) {
            prereqs.entry(*m).or_default().push(*p);
        }
    }
    let mut memo: HashMap<i64, i64> = HashMap::new();
    let mut nodes: Vec<GraphNode> = base
        .into_iter()
        .map(|(id, name, track, status)| {
            let mut guard = Vec::new();
            GraphNode {
                id,
                label: name,
                group: track,
                layer: depth_of(id, &prereqs, &mut memo, &mut guard),
                status,
            }
        })
        .collect();

    nodes.sort_by(|a, b| a.layer.cmp(&b.layer).then(a.group.cmp(&b.group)));
    Ok(Graph { nodes, edges })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_is_longest_prereq_chain() {
        // 3 ← 2 ← 1  (3 requires 2 requires 1)
        let mut prereqs: HashMap<i64, Vec<i64>> = HashMap::new();
        prereqs.insert(2, vec![1]);
        prereqs.insert(3, vec![2]);
        let mut memo = HashMap::new();
        let mut guard = Vec::new();
        assert_eq!(depth_of(1, &prereqs, &mut memo, &mut guard), 0);
        assert_eq!(depth_of(2, &prereqs, &mut memo, &mut guard), 1);
        assert_eq!(depth_of(3, &prereqs, &mut memo, &mut guard), 2);
    }

    #[test]
    fn depth_takes_the_max_over_multiple_prereqs() {
        // 4 requires both 1 (depth 0) and 3 (depth 2) → layer 3
        let mut prereqs: HashMap<i64, Vec<i64>> = HashMap::new();
        prereqs.insert(2, vec![1]);
        prereqs.insert(3, vec![2]);
        prereqs.insert(4, vec![1, 3]);
        let mut memo = HashMap::new();
        let mut guard = Vec::new();
        assert_eq!(depth_of(4, &prereqs, &mut memo, &mut guard), 3);
    }

    #[test]
    fn cycles_terminate_with_finite_depth() {
        // 4 ↔ 5 — a malformed loop must not recurse forever.
        let mut prereqs: HashMap<i64, Vec<i64>> = HashMap::new();
        prereqs.insert(4, vec![5]);
        prereqs.insert(5, vec![4]);
        let mut memo = HashMap::new();
        let mut guard = Vec::new();
        let d = depth_of(4, &prereqs, &mut memo, &mut guard);
        assert!(d <= 2, "cycle depth should be bounded, got {d}");
    }
}
