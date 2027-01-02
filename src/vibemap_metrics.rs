//! Small graph-metric helpers shared by legacy and v10 VibeMap builders.

use std::collections::HashMap;

use crate::vibemap::{MapEdge, MapNode};

fn depth_of(
    id: &str,
    outgoing: &HashMap<String, Vec<String>>,
    memo: &mut HashMap<String, usize>,
    visiting: &mut Vec<String>,
) -> usize {
    if let Some(&d) = memo.get(id) {
        return d;
    }
    if visiting.iter().any(|x| x == id) {
        return 0;
    }
    visiting.push(id.to_string());
    let mut child = 0usize;
    if let Some(nexts) = outgoing.get(id) {
        for n in nexts {
            child = child.max(1 + depth_of(n, outgoing, memo, visiting));
        }
    }
    visiting.pop();
    memo.insert(id.to_string(), child);
    child
}

pub fn fill_call_depths(nodes: &mut [MapNode], edges: &[MapEdge]) {
    let mut outgoing: HashMap<String, Vec<String>> = HashMap::new();
    for e in edges {
        let entry = outgoing.entry(e.from.clone()).or_default();
        if !entry.iter().any(|x| x == &e.to) {
            entry.push(e.to.clone());
        }
    }
    let mut memo = HashMap::new();
    let depths: Vec<usize> = nodes
        .iter()
        .map(|n| depth_of(&n.id, &outgoing, &mut memo, &mut Vec::new()))
        .collect();
    for (node, depth) in nodes.iter_mut().zip(depths) {
        node.call_depth = depth;
    }
}
