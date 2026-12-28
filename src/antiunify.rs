use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::tree::{Forest, NodeId};

/// Anti-unification state. One `Unifier` measuring several tree pairs treats them as children
/// of one common root: a pair of subtrees seen in an earlier call reuses its placeholder.
pub struct Unifier {
    /// `measure` stops once the distance reaches this; the costs are then lower bounds.
    limit: u32,
    placeholders: HashMap<(u64, u64), u32>,
    /// Leaf counts of the subtrees substituted on each side. A repeated pair counts once.
    pub cost: (u32, u32),
    /// Every substituted `(left, right, placeholder number)`, in source order.
    pub occurrences: Vec<(NodeId, NodeId, u32)>,
}

impl Unifier {
    pub fn new() -> Self {
        Self::within(u32::MAX)
    }

    /// For callers that only ask "is the distance below `limit`".
    pub fn within(limit: u32) -> Self {
        Self {
            limit,
            placeholders: HashMap::new(),
            cost: (0, 0),
            occurrences: Vec::new(),
        }
    }

    pub fn distance(&self) -> u32 {
        self.cost.0 + self.cost.1
    }

    /// Adds the cost of unifying `a` with `b` to this unifier and stops early once the
    /// distance reaches the limit. The forest stays unchanged.
    pub fn measure(&mut self, forest: &Forest, a: NodeId, b: NodeId) {
        // shortcut: 64-bit hash equality stands for structural equality, upgrade to
        // hash-consing if a collision is ever observed.
        if forest[a].hash == forest[b].hash {
            return;
        }
        let arity = forest[a].children.len();
        if forest[a].label == forest[b].label && arity == forest[b].children.len() {
            for i in 0..arity {
                if self.distance() >= self.limit {
                    return;
                }
                self.measure(forest, forest[a].children[i], forest[b].children[i]);
            }
            return;
        }
        self.substitute(forest, a, b);
    }

    /// The pattern of `a` and `b`: their common structure, with a numbered placeholder
    /// for each pair of subtrees that differ.
    pub fn pattern(forest: &mut Forest, a: NodeId, b: NodeId) -> NodeId {
        Self::new().build(forest, a, b)
    }

    fn build(&mut self, forest: &mut Forest, a: NodeId, b: NodeId) -> NodeId {
        if forest[a].hash == forest[b].hash {
            return a;
        }
        let arity = forest[a].children.len();
        if forest[a].label == forest[b].label && arity == forest[b].children.len() {
            let children = (0..arity)
                .map(|i| {
                    let (x, y) = (forest[a].children[i], forest[b].children[i]);
                    self.build(forest, x, y)
                })
                .collect();
            return forest.add(forest[a].label, children, (0, 0));
        }
        let k = self.substitute(forest, a, b);
        forest.placeholder(k)
    }

    /// Records the substitution of `a` and `b`; returns its placeholder number.
    fn substitute(&mut self, forest: &Forest, a: NodeId, b: NodeId) -> u32 {
        let next = self.placeholders.len() as u32 + 1;
        let k = match self.placeholders.entry((forest[a].hash, forest[b].hash)) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                self.cost.0 += substituted_size(forest, a);
                self.cost.1 += substituted_size(forest, b);
                *entry.insert(next)
            }
        };
        self.occurrences.push((a, b, k));
        k
    }
}

/// A placeholder that stays a placeholder leaves the pattern unchanged: cost 0.
fn substituted_size(forest: &Forest, id: NodeId) -> u32 {
    if forest.is_placeholder(id) {
        0
    } else {
        forest[id].size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::testing::tree;

    fn unify(left: &str, right: &str) -> (String, u32) {
        let mut forest = Forest::default();
        let (a, b) = (tree(&mut forest, left), tree(&mut forest, right));
        let mut unifier = Unifier::new();
        unifier.measure(&forest, a, b);
        let pattern = Unifier::pattern(&mut forest, a, b);
        (forest.show(pattern), unifier.distance())
    }

    #[test]
    fn differing_subtrees_become_placeholders() {
        assert_eq!(
            unify("Add(Name(i),Name(j))", "Add(Name(n),Const(1))"),
            ("Add(Name(?1),?2)".to_owned(), 4)
        );
    }

    #[test]
    fn same_pair_shares_one_placeholder() {
        assert_eq!(
            unify("Add(Name(i),Name(i))", "Add(Name(j),Name(j))"),
            ("Add(Name(?1),Name(?1))".to_owned(), 2)
        );
    }

    #[test]
    fn structure_mismatch_cuts_at_the_top() {
        assert_eq!(
            unify(
                "Add(Add(Name(a),Name(b)),Name(c))",
                "Add(Name(a),Add(Name(b),Name(c)))"
            ),
            ("Add(?1,?2)".to_owned(), 6)
        );
    }

    #[test]
    fn different_arity_does_not_unify() {
        assert_eq!(unify("Call(f,Name(a))", "Call(f,Name(a),Name(b))").0, "?1");
    }

    #[test]
    fn statement_sequence_shares_placeholders() {
        let mut forest = Forest::default();
        let sequence = |forest: &mut Forest, v: &str| {
            [
                tree(forest, &format!("Assign(Name({v}),Const(0))")),
                tree(forest, &format!("AugAssign(Name({v}),Const(1))")),
                tree(forest, &format!("Call(Name(f),Name({v}))")),
            ]
        };
        let (left, right) = (sequence(&mut forest, "i"), sequence(&mut forest, "j"));
        let mut unifier = Unifier::new();
        for (a, b) in left.into_iter().zip(right) {
            unifier.measure(&forest, a, b);
        }
        assert_eq!(unifier.distance(), 2);
        assert_eq!(unifier.occurrences.len(), 3);
    }

    #[test]
    fn kept_placeholder_costs_nothing_on_the_pattern_side() {
        let mut forest = Forest::default();
        let a = tree(&mut forest, "Add(Name(i),Name(j))");
        let b = tree(&mut forest, "Add(Name(n),Const(1))");
        let c = tree(&mut forest, "Add(Name(m),Mul(Const(2),Name(n)))");
        let pattern = Unifier::pattern(&mut forest, a, b);
        let mut unifier = Unifier::new();
        unifier.measure(&forest, pattern, c);
        assert_eq!(unifier.cost, (0, 3));
    }
}
