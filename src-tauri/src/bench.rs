//! Dev-only performance bench (PRD §8 — the app must stay responsive against a
//! large multi-year corpus: tens of thousands of cards/notes/highlights).
//!
//! Seeds a throwaway database with synthetic data at scale and times the queries
//! that gate daily use — the review queue, global search, and the cross-domain
//! dashboard rollup — proving they stay responsive without loading whole corpora
//! into memory. Compiled only under `cfg(test)` so it never ships and never
//! touches the real vault. The heavy test is `#[ignore]`d; run it explicitly to
//! report numbers:
//!
//! ```text
//! cargo test --lib bench -- --ignored --nocapture
//! ```

use crate::error::Result;
use chrono::{Duration, Utc};
use rusqlite::{params, Connection};

const DECKS: i64 = 15; // one per track, mirroring the curriculum's 15 domains
const RESOURCES: i64 = 50;

/// Bulk-seed `cards` cards across [`DECKS`] decks (mixed states + due dates),
/// `notes` notes, and `highlights` highlights (a quarter prioritized as IR
/// extracts) into an already-migrated, empty DB. All inserts share one
/// transaction; the FTS triggers fire throughout, so this also exercises index
/// maintenance at scale.
pub fn seed_bench(conn: &mut Connection, cards: i64, notes: i64, highlights: i64) -> Result<()> {
    let now = Utc::now();
    let now_s = crate::util::to_iso(now);
    let tx = conn.transaction()?;

    for t in 0..DECKS {
        tx.execute(
            "INSERT INTO track(id,name,sort_order,archived,created_at,updated_at)
             VALUES (?1,?2,?1,0,?3,?3)",
            params![t + 1, format!("Track {t}"), now_s],
        )?;
        tx.execute(
            "INSERT INTO deck(id,name,track_id,created_at,updated_at)
             VALUES (?1,?2,?1,?3,?3)",
            params![t + 1, format!("Deck {t}"), now_s],
        )?;
    }

    {
        let mut stmt = tx.prepare(
            "INSERT INTO card(deck_id,card_type,front,back,due,stability,difficulty,state,
                              reps,lapses,suspended,created_at,updated_at)
             VALUES (?1,'basic',?2,?3,?4,?5,5.0,?6,0,0,0,?7,?7)",
        )?;
        for i in 0..cards {
            let deck = (i % DECKS) + 1;
            // ~70% review, ~20% learning, ~10% new.
            let state = match i % 10 {
                0 | 1 => 1i64,
                2 => 0,
                _ => 2,
            };
            // Spread due dates across ±30 days, so roughly half are due now.
            let offset = (i % 60) - 30;
            let due = crate::util::to_iso(now + Duration::days(offset));
            let stab = ((i % 200) as f64) + 1.0;
            stmt.execute(params![
                deck,
                format!("Card {i} alpha{}", i % 1000),
                format!("Answer {i}"),
                due,
                stab,
                state,
                now_s
            ])?;
        }
    }

    {
        let mut stmt = tx.prepare(
            "INSERT INTO note(title,file_path,note_type,created_at,updated_at)
             VALUES (?1,?2,'permanent',?3,?3)",
        )?;
        for i in 0..notes {
            stmt.execute(params![
                format!("Note {i} beta{}", i % 1000),
                format!("n{i}.md"),
                now_s
            ])?;
        }
    }

    {
        let mut rs = tx.prepare(
            "INSERT INTO resource(id,title,public_domain,acquire_status,sort_order,created_at,updated_at)
             VALUES (?1,?2,0,'owned',?1,?3,?3)",
        )?;
        for r in 0..RESOURCES {
            rs.execute(params![r + 1, format!("Resource {r}"), now_s])?;
        }
    }

    {
        let mut hs = tx.prepare(
            "INSERT INTO highlight(resource_id,quote,note,priority,processed,created_at)
             VALUES (?1,?2,NULL,?3,0,?4)",
        )?;
        for i in 0..highlights {
            let res = (i % RESOURCES) + 1;
            let priority: Option<i64> = if i % 4 == 0 { Some((i % 5) + 1) } else { None };
            hs.execute(params![
                res,
                format!("Highlight {i} gamma{}", i % 1000),
                priority,
                now_s
            ])?;
        }
    }

    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::vault::Vault;
    use std::time::Instant;

    #[test]
    #[ignore = "heavy corpus bench; run with --ignored --nocapture to report numbers"]
    fn large_corpus_stays_responsive() {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vault = Vault::new(root.clone());
        vault.ensure_dirs().unwrap();
        let mut conn = db::open(&vault.db_path()).unwrap();

        let t0 = Instant::now();
        seed_bench(&mut conn, 30_000, 10_000, 20_000).unwrap();
        let seed_ms = t0.elapsed().as_millis();

        let now_s = crate::util::now_iso();

        let t = Instant::now();
        let due: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM card WHERE suspended=0 AND state!=0 AND due<=?1",
                params![now_s],
                |r| r.get(0),
            )
            .unwrap();
        let queue_ms = t.elapsed().as_millis();

        let t = Instant::now();
        let _next: i64 = conn
            .query_row(
                "SELECT c.id FROM card c JOIN deck d ON d.id=c.deck_id
                 WHERE c.suspended=0 AND c.state!=0 AND c.due<=?1 ORDER BY c.due ASC LIMIT 1",
                params![now_s],
                |r| r.get(0),
            )
            .unwrap();
        let next_ms = t.elapsed().as_millis();

        let t = Instant::now();
        let hits: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH 'alpha1*'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let search_ms = t.elapsed().as_millis();

        let t = Instant::now();
        let rollup: Vec<(Option<i64>, i64, i64)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT d.track_id, COUNT(*),
                            SUM(CASE WHEN c.state=2 AND c.stability>=21 THEN 1 ELSE 0 END)
                     FROM card c JOIN deck d ON d.id=c.deck_id
                     GROUP BY d.track_id",
                )
                .unwrap();
            let v = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            v
        };
        let dash_ms = t.elapsed().as_millis();

        eprintln!(
            "\nBENCH (30k cards / 10k notes / 20k highlights):\n  seed              = {seed_ms} ms\n  review due_count  = {queue_ms} ms ({due} due)\n  next_review_card  = {next_ms} ms\n  fts search        = {search_ms} ms ({hits} hits)\n  dashboard rollup  = {dash_ms} ms ({} tracks)\n",
            rollup.len()
        );

        // Gate against an accidental full-scan regression (e.g. a dropped index).
        assert!(queue_ms < 250, "review_queue must stay responsive (<250ms)");
        assert!(
            next_ms < 250,
            "next_review_card must stay responsive (<250ms)"
        );
        assert!(search_ms < 250, "fts search must stay responsive (<250ms)");
        assert!(
            dash_ms < 250,
            "dashboard rollup must stay responsive (<250ms)"
        );

        drop(conn);
        let _ = std::fs::remove_dir_all(&root);
    }
}
