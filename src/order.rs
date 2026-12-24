//! Merge order for outstanding build tickets in dispatch order.

use anyhow::{Result, bail};

use crate::store::{Row, State};

pub fn plan(rows: &[Row]) -> Result<Vec<(&Row, Vec<&Row>)>> {
    // Dispatch rejects overlapping ranges. Keep the kind on each edge for diagnostics.
    let mut before = vec![Vec::new(); rows.len()];
    for (i, row) in rows.iter().enumerate() {
        for (kind, block) in &row.spec.reserves {
            let (start, _) = block.range()?;
            for (j, other) in rows.iter().enumerate() {
                if let Some(lower) = other.spec.reserves.get(kind)
                    && lower.range()?.1 < start
                {
                    before[i].push((j, kind));
                }
            }
        }
    }

    let mut remaining = vec![true; rows.len()];
    let mut result = Vec::new();
    for _ in rows {
        // Clear ready, unaccepted tickets first so they don't delay an accepted
        // ticket in the dispatch tie-break. They still appear in its warnings.
        let next = (0..rows.len())
            .filter(|&i| remaining[i] && before[i].iter().all(|&(j, _)| !remaining[j]))
            .min_by_key(|&i| rows[i].state == State::Accepted);
        let Some(i) = next else {
            // Every remaining ticket has a predecessor. Follow them until one repeats.
            let mut at = remaining.iter().position(|&r| r).unwrap();
            let mut path = Vec::new();
            let mut edges = Vec::new();
            loop {
                if let Some(start) = path.iter().position(|&i| i == at) {
                    bail!("Conflicting merge order: {}", edges[start..].join(", "));
                }
                path.push(at);
                let &(prev, kind) = before[at].iter().find(|&&(j, _)| remaining[j]).unwrap();
                edges.push(format!(
                    "{} before {} ({kind})",
                    rows[prev].id(),
                    rows[at].id()
                ));
                at = prev;
            }
        };
        remaining[i] = false;
        if rows[i].state == State::Accepted {
            let mut lower = Vec::new();
            for &(j, _) in &before[i] {
                if rows[j].state != State::Accepted && !lower.contains(&j) {
                    lower.push(j);
                }
            }
            result.push((&rows[i], lower.into_iter().map(|j| &rows[j]).collect()));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn accepted(id: &str, reserves: serde_json::Value) -> Row {
        let spec = serde_json::from_value(json!({
            "id": id, "title": id, "to": "codex", "reserves": reserves
        }))
        .unwrap();
        let mut row = Row::new(
            "project",
            spec,
            Default::default(),
            String::new(),
            String::new(),
        );
        row.state = State::Accepted;
        row
    }

    fn ids(rows: &[Row]) -> Vec<&str> {
        plan(rows)
            .unwrap()
            .into_iter()
            .map(|(row, _)| row.id())
            .collect()
    }

    #[test]
    fn no_reserves_keeps_dispatch_order() {
        assert_eq!(
            ids(&[accepted("B", json!({})), accepted("A", json!({}))]),
            ["B", "A"]
        );
    }

    #[test]
    fn one_kind_compares_numbers() {
        assert_eq!(
            ids(&[
                accepted("A", json!({"migration": "10-11"})),
                accepted("B", json!({"migration": "9"})),
            ]),
            ["B", "A"]
        );
    }

    #[test]
    fn two_kinds_agree() {
        assert_eq!(
            ids(&[
                accepted("A", json!({"migration": 10, "code": 5})),
                accepted("B", json!({"migration": 9, "code": 4})),
            ]),
            ["B", "A"]
        );
    }

    #[test]
    fn two_kinds_disagree() {
        let error = plan(&[
            accepted("T-001", json!({"migration": 10, "code": 4})),
            accepted("T-002", json!({"migration": 9, "code": 5})),
        ])
        .unwrap_err()
        .to_string();
        assert!(error.contains("T-002 before T-001 (migration)"));
        assert!(error.contains("T-001 before T-002 (code)"));
    }

    #[test]
    fn three_ticket_cycle() {
        let error = plan(&[
            accepted("A", json!({"migration": 1, "code": 2})),
            accepted("B", json!({"migration": 2, "event": 1})),
            accepted("C", json!({"event": 2, "code": 1})),
        ])
        .unwrap_err()
        .to_string();
        assert!(error.contains("A before B (migration)"));
        assert!(error.contains("B before C (event)"));
        assert!(error.contains("C before A (code)"));
    }

    #[test]
    fn unaccepted_lower_ticket_warns_once_across_kinds() {
        let mut rows = [
            accepted("A", json!({"migration": 10, "code": 5})),
            accepted("B", json!({"migration": 9, "code": 4})),
            accepted("C", json!({"event": 1})),
        ];
        rows[1].state = State::Running;
        let plan = plan(&rows).unwrap();
        assert_eq!(ids(&rows), ["A", "C"]);
        assert_eq!(plan[0].1.len(), 1);
        assert_eq!(plan[0].1[0].id(), "B");
        assert!(plan[1].1.is_empty());
    }
}
