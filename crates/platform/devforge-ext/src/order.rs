//! Ordering of extensions within one point.

use serde::{Deserialize, Serialize};

/// Where an extension goes relative to the others. Extensions without constraints keep their
/// registration order. Constraints naming unknown extensions are ignored; extensions caught in a
/// cycle keep their registration order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "id")]
pub enum Order {
    First,
    #[default]
    Any,
    Last,
    Before(String),
    After(String),
}

/// Returns a permutation of `0..items.len()`. `items[i]` is `(item id, order)`. Also used to
/// arrange other ordered contributions, such as menu entries.
pub fn resolve(items: &[(Option<&str>, &Order)]) -> Vec<usize> {
    let count = items.len();
    let index_of = |id: &str| items.iter().position(|(own, _)| *own == Some(id));
    // edges[a] contains b when a must come before b.
    let mut edges = vec![Vec::new(); count];
    let mut incoming = vec![0_usize; count];
    let mut add_edge = |from: usize, to: usize, edges: &mut Vec<Vec<usize>>| {
        if from != to && !edges[from].contains(&to) {
            edges[from].push(to);
            incoming[to] += 1;
        }
    };
    let bucket = |order: &Order| match order {
        Order::First => 0,
        Order::Last => 2,
        _ => 1,
    };
    for (index, (_, order)) in items.iter().enumerate() {
        match order {
            Order::Before(other) => {
                if let Some(target) = index_of(other) {
                    add_edge(index, target, &mut edges);
                }
            }
            Order::After(other) => {
                if let Some(target) = index_of(other) {
                    add_edge(target, index, &mut edges);
                }
            }
            _ => {}
        }
    }
    // Kahn's algorithm, always taking the ready item with the lowest (bucket, registration).
    let mut placed = vec![false; count];
    let mut result = Vec::with_capacity(count);
    while result.len() < count {
        let next = (0..count)
            .filter(|&i| !placed[i] && incoming[i] == 0)
            .min_by_key(|&i| (bucket(items[i].1), i))
            // A cycle: break it at the earliest remaining item.
            .or_else(|| (0..count).find(|&i| !placed[i]));
        let Some(next) = next else { break };
        placed[next] = true;
        result.push(next);
        for &to in &edges[next] {
            incoming[to] = incoming[to].saturating_sub(1);
        }
    }
    result
}

#[cfg(test)]
#[path = "order_test.rs"]
mod tests;
