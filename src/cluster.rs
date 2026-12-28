use std::collections::HashMap;

use crate::antiunify::Unifier;
use crate::tree::{Forest, NodeId};

pub struct Clusters {
    /// Cluster of each input statement.
    pub of_stmt: Vec<u32>,
    /// Size of each cluster's pattern.
    pub size: Vec<u32>,
}

/// Two passes. Pass 1 grows patterns: a statement joins the cluster with the lowest
/// `n * cost(pattern side) + cost(statement side)` if that is below `threshold`, else
/// it founds a cluster. Pass 2 assigns each statement to the nearest final pattern,
/// because patterns moved while pass 1 ran. Only statements with the same d-cap compare.
pub fn cluster(forest: &mut Forest, stmts: &[NodeId], depth: u32, threshold: u32) -> Clusters {
    // (pattern, statements joined, leaves of the pattern that are no placeholder)
    let mut patterns: Vec<(NodeId, u32, u32)> = Vec::new();
    let mut buckets: HashMap<u64, Vec<usize>> = HashMap::new();
    for &stmt in stmts {
        let bucket = buckets.entry(forest.cap_hash(stmt, depth)).or_default();
        // (cost, pattern-side cost, cluster) of the cheapest cluster below the threshold.
        // The cost is at least the distance, so the best cost so far bounds the search.
        let mut best: Option<(u32, u32, usize)> = None;
        for &c in bucket.iter() {
            let bound = best.map_or(threshold, |b| b.0);
            let (pattern, n, leaves) = patterns[c];
            if leaves.abs_diff(forest[stmt].size) >= bound {
                continue;
            }
            let mut unifier = Unifier::within(bound);
            unifier.unify(forest, pattern, stmt, false);
            let cost = n * unifier.cost.0 + unifier.cost.1;
            if cost < bound {
                best = Some((cost, unifier.cost.0, c));
            }
        }
        match best {
            Some((_, pattern_cost, c)) => {
                if pattern_cost > 0 {
                    patterns[c].0 = Unifier::new().unify(forest, patterns[c].0, stmt, true);
                    patterns[c].2 = leaves(forest, patterns[c].0);
                }
                patterns[c].1 += 1;
            }
            None => {
                bucket.push(patterns.len());
                patterns.push((stmt, 1, forest[stmt].size));
            }
        }
    }

    let mut nearest: HashMap<u64, u32> = HashMap::new();
    let of_stmt = stmts
        .iter()
        .map(|&stmt| {
            *nearest.entry(forest[stmt].hash).or_insert_with(|| {
                let (mut best, mut best_distance) = (0, u32::MAX);
                for &c in &buckets[&forest.cap_hash(stmt, depth)] {
                    if patterns[c].2.abs_diff(forest[stmt].size) >= best_distance {
                        continue;
                    }
                    let mut unifier = Unifier::within(best_distance);
                    unifier.unify(forest, patterns[c].0, stmt, false);
                    if unifier.distance() < best_distance {
                        (best, best_distance) = (c as u32, unifier.distance());
                    }
                }
                best
            })
        })
        .collect();
    let size = patterns.iter().map(|&(p, ..)| forest[p].size).collect();
    Clusters { of_stmt, size }
}

/// Leaves that are no placeholder. Each one is kept or substituted when the pattern
/// meets a statement, and likewise each statement leaf, so the distance is about
/// the difference between this count and the statement's size, or more.
// shortcut: a substituted pair that repeats counts once, so the true distance can be
// lower and the size check can skip a cluster that would have won; drop the check if
// clustering quality ever matters more than speed.
fn leaves(forest: &Forest, id: NodeId) -> u32 {
    let node = &forest[id];
    if node.children.is_empty() {
        return !forest.is_placeholder(id) as u32;
    }
    node.children.iter().map(|&c| leaves(forest, c)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::testing::tree;

    #[test]
    fn similar_statements_share_a_cluster() {
        let mut forest = Forest::default();
        let stmts = [
            "AugAssign(Name(i),Name(j))",
            "Incr(Name(i))",
            "AugAssign(Name(m),Mul(Const(2),Name(n)))",
            "Incr(Name(j))",
        ]
        .map(|text| tree(&mut forest, text));
        let clusters = cluster(&mut forest, &stmts, 1, 10);
        assert_eq!(clusters.of_stmt, [0, 1, 0, 1]);
        assert_eq!(clusters.size, [2, 1]);
    }

    #[test]
    fn a_cost_equal_to_the_threshold_founds_a_cluster() {
        let mut forest = Forest::default();
        // Pattern side costs 1, statement side 9: cost 10.
        let stmts = ["S(Const(1))", "S(K(a,b,c,d,e,f,g,h,i))"].map(|t| tree(&mut forest, t));
        assert_eq!(cluster(&mut forest, &stmts, 1, 10).of_stmt, [0, 1]);
    }

    #[test]
    fn a_large_cluster_resists_generalization() {
        // Pattern side costs 2, statement side 3: cost 5 for one member, 11 for four.
        let (member, other) = ("S(Name(a),Const(1))", "S(Name(b),K(x,y))");
        let ids = |texts: &[&str]| {
            let mut forest = Forest::default();
            let stmts: Vec<_> = texts.iter().map(|t| tree(&mut forest, t)).collect();
            cluster(&mut forest, &stmts, 1, 10).of_stmt
        };
        assert_eq!(ids(&[member, other]), [0, 0]);
        assert_eq!(
            ids(&[member, member, member, member, other]),
            [0, 0, 0, 0, 1]
        );
    }

    #[test]
    fn a_generalized_pattern_keeps_accepting_renames() {
        let mut forest = Forest::default();
        let stmts: Vec<_> = (0..12)
            .map(|k| tree(&mut forest, &format!("S(Name(v{k}),X(p,q,r))")))
            .collect();
        assert_eq!(cluster(&mut forest, &stmts, 1, 10).of_stmt, [0; 12]);
    }

    #[test]
    fn large_statements_join_a_generalized_pattern() {
        let mut forest = Forest::default();
        let stmts: Vec<_> = (0..3)
            .map(|k| {
                tree(
                    &mut forest,
                    &format!("S(Name(v{k}),X(a,b,c,d,e,f,g,h,i,j,k))"),
                )
            })
            .collect();
        assert_eq!(cluster(&mut forest, &stmts, 1, 10).of_stmt, [0, 0, 0]);
    }

    #[test]
    fn distant_statements_found_new_clusters() {
        let mut forest = Forest::default();
        let stmts = [
            "Call(Name(f),Name(a))",
            "Call(Attr(Name(o),Name(m)),Args(Name(a),Name(b),Name(c),Name(d),Name(e),Name(g),Name(h),Name(k)))",
        ]
        .map(|text| tree(&mut forest, text));
        assert_eq!(cluster(&mut forest, &stmts, 1, 10).of_stmt, [0, 1]);
    }
}
