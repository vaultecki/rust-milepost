use std::collections::{BTreeMap, BTreeSet};

use crate::model::Id;

/// Finds the groups of nodes that can reach each other, including single nodes
/// that refer to themselves. References to unknown nodes are ignored.
pub(super) fn find(graph: &BTreeMap<Id, &[Id]>) -> Vec<Vec<Id>> {
    // Repeatedly drop nodes without outgoing references. In the normal case
    // without cycles nothing is left for the expensive part below.
    let mut incoming: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    let mut outgoing: BTreeMap<Id, usize> = BTreeMap::new();
    for (node, targets) in graph {
        let known = targets.iter().filter(|target| graph.contains_key(target));
        let mut count = 0;
        for target in known {
            incoming.entry(*target).or_default().push(*node);
            count += 1;
        }
        outgoing.insert(*node, count);
    }
    let mut finished: Vec<Id> = outgoing
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(node, _)| *node)
        .collect();
    while let Some(node) = finished.pop() {
        outgoing.remove(&node);
        for source in incoming.get(&node).into_iter().flatten() {
            if let Some(count) = outgoing.get_mut(source) {
                *count -= 1;
                if *count == 0 {
                    finished.push(*source);
                }
            }
        }
    }

    let reachable: BTreeMap<Id, BTreeSet<Id>> = outgoing
        .keys()
        .map(|node| (*node, reachable_from(*node, graph)))
        .collect();
    let mut groups = BTreeSet::new();
    for (node, targets) in &reachable {
        if targets.contains(node) {
            let group: Vec<Id> = targets
                .iter()
                .filter(|target| {
                    reachable
                        .get(target)
                        .is_some_and(|back| back.contains(node))
                })
                .copied()
                .collect();
            groups.insert(group);
        }
    }
    groups.into_iter().collect()
}

/// Contains `start` itself only if it lies on a cycle.
fn reachable_from(start: Id, graph: &BTreeMap<Id, &[Id]>) -> BTreeSet<Id> {
    let mut found = BTreeSet::new();
    let mut open = vec![start];
    while let Some(node) = open.pop() {
        for target in graph.get(&node).copied().into_iter().flatten() {
            if found.insert(*target) {
                open.push(*target);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `find` on nodes numbered from 0 and returns the groups as numbers.
    fn cycles(edges: &[&[usize]]) -> Vec<Vec<usize>> {
        let ids: Vec<Id> = edges.iter().map(|_| Id::generate()).collect();
        let targets: Vec<Vec<Id>> = edges
            .iter()
            .map(|targets| targets.iter().map(|target| ids[*target]).collect())
            .collect();
        let graph = ids
            .iter()
            .copied()
            .zip(targets.iter().map(Vec::as_slice))
            .collect();
        let number = |id: &Id| ids.iter().position(|other| other == id).unwrap();
        find(&graph)
            .iter()
            .map(|group| group.iter().map(number).collect())
            .collect()
    }

    #[test]
    fn finds_exactly_the_nodes_on_cycles() {
        assert!(cycles(&[]).is_empty());
        assert!(cycles(&[&[], &[0], &[0], &[1, 2]]).is_empty());
        assert_eq!(cycles(&[&[0]]), [[0]]);
        // 0 leads into the first cycle, 3 connects both without being on one.
        assert_eq!(
            cycles(&[&[1], &[2], &[1, 3], &[4], &[5], &[4]]),
            [[1, 2], [4, 5]]
        );
    }

    #[test]
    fn unknown_targets_are_ignored_and_long_chains_work() {
        let ids: Vec<Id> = (0..20_000).map(|_| Id::generate()).collect();
        let unknown = [Id::generate()];
        let mut graph: BTreeMap<Id, &[Id]> =
            ids.windows(2).map(|pair| (pair[1], &pair[..1])).collect();
        graph.insert(ids[0], &unknown);
        assert!(find(&graph).is_empty());
    }
}
