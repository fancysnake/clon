use std::ops::Range;

use crate::antiunify::Unifier;
use crate::cluster::cluster;
use crate::lang::Sources;
use crate::tree::{Forest, NodeId};

#[derive(clap::Args)]
pub struct Thresholds {
    /// Report a pair only if its anti-unification distance is below this
    #[arg(long, default_value_t = 5)]
    pub distance_threshold: u32,
    /// Report a pair only if the names and constants its statement patterns share number at least this
    #[arg(long, default_value_t = 5)]
    pub size_threshold: u32,
    /// Report a pair only if its larger fragment spans at least this many lines
    #[arg(long, default_value_t = 5)]
    pub min_lines: u32,
    /// Highest cost at which a statement joins an existing cluster
    #[arg(long, default_value_t = 10)]
    pub clustering_threshold: u32,
    /// Statements cluster together only if their trees agree down to this depth
    #[arg(long, default_value_t = 3)]
    pub hashing_depth: u32,
}

/// Two statement ranges of `Sources::stmts` with equal length. `size` sums the pattern
/// sizes of the statements' clusters; both sides have the same clusters.
#[derive(Debug, PartialEq)]
pub struct ClonePair {
    pub a: Range<usize>,
    pub b: Range<usize>,
    pub distance: u32,
    pub size: u32,
}

pub fn detect(forest: &mut Forest, sources: &Sources, thresholds: &Thresholds) -> Vec<ClonePair> {
    let nodes: Vec<NodeId> = sources.stmts.iter().map(|s| s.node).collect();
    let clusters = cluster(
        forest,
        &nodes,
        thresholds.hashing_depth,
        thresholds.clustering_threshold,
    );
    // sizes[i]: summed pattern sizes of statements before i. A pattern's size counts
    // the leaves its statements share, so a run of statements from catch-all clusters
    // stays small and is pruned before the pair search.
    let mut sizes = vec![0];
    for &c in &clusters.of_stmt {
        sizes.push(sizes[sizes.len() - 1] + clusters.size[c as usize]);
    }
    let size = |range: &Range<usize>| sizes[range.end] - sizes[range.start];

    let lines = |range: &Range<usize>| {
        sources.stmts[range.end - 1].lines.1 + 1 - sources.stmts[range.start].lines.0
    };

    let mut pairs = Vec::new();
    for (p, q, len) in candidates(&clusters.of_stmt, sources, |r| size(&r), thresholds) {
        // Longest window from each start that stays below the distance threshold.
        // Distance only grows with the window, so a window that ends no later than
        // an earlier one lies inside it.
        let mut reach = 0;
        for start in 0..len {
            let mut unifier = Unifier::within(thresholds.distance_threshold);
            let (mut end, mut distance) = (start, 0);
            while end < len {
                unifier.unify(forest, nodes[p + end], nodes[q + end], false);
                if unifier.distance() >= thresholds.distance_threshold {
                    break;
                }
                distance = unifier.distance();
                end += 1;
            }
            let (a, b) = (p + start..p + end, q + start..q + end);
            if end > reach.max(start)
                && size(&a) >= thresholds.size_threshold
                && lines(&a).max(lines(&b)) >= thresholds.min_lines
            {
                pairs.push(ClonePair {
                    size: size(&a),
                    a,
                    b,
                    distance,
                });
            }
            reach = reach.max(end);
            if end == len {
                break;
            }
        }
    }
    drop_nested(pairs, sources)
}

/// Phase 2: maximal pairs `(p, q, len)`, `p < q`, of equal cluster-id runs inside
/// statement sequences, at least `size_threshold` large and not overlapping.
fn candidates(
    ids: &[u32],
    sources: &Sources,
    size: impl Fn(Range<usize>) -> u32,
    thresholds: &Thresholds,
) -> Vec<(usize, usize, usize)> {
    let suffix = |i: usize| &ids[i..sources.seq(i).end];
    let mut order: Vec<usize> = (0..ids.len()).collect();
    order.sort_unstable_by(|&a, &b| suffix(a).cmp(suffix(b)));
    let common = |a: usize, b: usize| {
        suffix(a)
            .iter()
            .zip(suffix(b))
            .take_while(|(x, y)| x == y)
            .count()
    };

    let mut found = Vec::new();
    // shortcut: quadratic in the count of suffixes sharing a large-enough prefix,
    // upgrade to LCP-interval enumeration if one repeated block dominates the input.
    for i in 0..order.len() {
        let mut len = usize::MAX;
        for j in i + 1..order.len() {
            len = len.min(common(order[j - 1], order[j]));
            if len == 0 || size(order[i]..order[i] + len) < thresholds.size_threshold {
                break;
            }
            let (p, q) = (order[i].min(order[j]), order[i].max(order[j]));
            let (p_seq, q_seq) = (sources.seq(p), sources.seq(q));
            if p > p_seq.start && q > q_seq.start && ids[p - 1] == ids[q - 1] {
                continue; // the pair one statement earlier covers this one
            }
            let len = if p_seq == q_seq { len.min(q - p) } else { len };
            if size(p..p + len) >= thresholds.size_threshold {
                found.push((p, q, len));
            }
        }
    }
    found
}

/// Drops a pair when both its sides lie inside the sides of another pair, e.g. two
/// function bodies when the two functions are already reported.
fn drop_nested(mut pairs: Vec<ClonePair>, sources: &Sources) -> Vec<ClonePair> {
    let lines = |range: &Range<usize>| {
        let (first, last) = (&sources.stmts[range.start], &sources.stmts[range.end - 1]);
        (first.file, first.lines.0, last.lines.1)
    };
    let spans: Vec<_> = pairs.iter().map(|p| (lines(&p.a), lines(&p.b))).collect();
    let inside = |x: (u32, u32, u32), y: (u32, u32, u32)| x.0 == y.0 && x.1 >= y.1 && x.2 <= y.2;
    // shortcut: compares all pairs of results, upgrade to an interval index if reports
    // reach tens of thousands of pairs.
    let nested = |i: usize| {
        let (a, b) = spans[i];
        spans.iter().enumerate().any(|(j, &(c, d))| {
            let covers = (inside(a, c) && inside(b, d)) || (inside(a, d) && inside(b, c));
            covers && (spans[i] != spans[j] || j < i) && i != j
        })
    };
    let keep: Vec<bool> = (0..pairs.len()).map(|i| !nested(i)).collect();
    let mut keep = keep.into_iter();
    pairs.retain(|_| keep.next().unwrap());
    for pair in &mut pairs {
        if lines(&pair.b) < lines(&pair.a) {
            std::mem::swap(&mut pair.a, &mut pair.b);
        }
    }
    pairs.sort_by_key(|p| (lines(&p.a), lines(&p.b)));
    pairs
}

#[cfg(all(test, feature = "python"))]
mod tests {
    use super::*;
    use crate::lang::LANGUAGES;

    const THRESHOLDS: Thresholds = Thresholds {
        distance_threshold: 5,
        size_threshold: 20,
        min_lines: 1,
        clustering_threshold: 10,
        hashing_depth: 3,
    };

    type Lines = (u32, u32);

    fn clone_lines(text: &str) -> Vec<(Lines, Lines, u32)> {
        let (mut forest, mut sources) = (Forest::default(), Sources::default());
        sources
            .add_file(&mut forest, &LANGUAGES[0], "t.py".into(), text.to_owned())
            .unwrap();
        let lines = |r: &Range<usize>| {
            (
                sources.stmts[r.start].lines.0,
                sources.stmts[r.end - 1].lines.1,
            )
        };
        detect(&mut forest, &sources, &THRESHOLDS)
            .iter()
            .map(|p| (lines(&p.a), lines(&p.b), p.distance))
            .collect()
    }

    const BODY: &str = "    total = 0
    for item in items:
        if item.price > limit:
            total += item.price * item.count
        else:
            total += item.price
    report(total, limit)
    audit(total, items)
";

    #[test]
    fn renamed_function_is_one_clone() {
        let text = format!(
            "def first(items, limit):\n{BODY}\n\ndef second(items, limit):\n{}",
            BODY.replace("total", "result")
        );
        assert_eq!(clone_lines(&text), [((1, 9), (12, 20), 4)]);
    }

    #[test]
    fn short_fragments_are_dropped() {
        let text = format!("def first(items, limit):\n{BODY}\n\ndef second(items, limit):\n{BODY}");
        let found = |min_lines| {
            let (mut forest, mut sources) = (Forest::default(), Sources::default());
            sources
                .add_file(&mut forest, &LANGUAGES[0], "t.py".into(), text.clone())
                .unwrap();
            let thresholds = Thresholds {
                min_lines,
                ..THRESHOLDS
            };
            detect(&mut forest, &sources, &thresholds).len()
        };
        assert_eq!((found(9), found(10)), (1, 0));
    }

    #[test]
    fn clone_inside_different_functions_is_found() {
        let text = format!(
            "def first(items, limit):\n    open_log()\n{BODY}\n\ndef second(a, b, c, items, limit):\n{BODY}    return a + b + c\n"
        );
        assert_eq!(clone_lines(&text), [((3, 10), (14, 21), 0)]);
    }

    #[test]
    fn window_starts_after_a_statement_that_differs_too_much() {
        let text = format!(
            "def first(items, limit):\n    setup(alpha, beta, gamma)\n{BODY}\n\n\
             def second(items, limit):\n    setup(one, two, three)\n{BODY}"
        );
        assert_eq!(clone_lines(&text), [((3, 10), (15, 22), 0)]);
    }

    #[test]
    fn three_copies_are_three_pairs() {
        let text = format!(
            "def one(items, limit):\n{BODY}\n\ndef two(items, limit, a, b, c):\n{BODY}\n\n\
             def three(items, limit, d, e, f, g, h, i):\n{BODY}"
        );
        assert_eq!(
            clone_lines(&text),
            [
                ((2, 9), (13, 20), 0),
                ((2, 9), (24, 31), 0),
                ((13, 20), (24, 31), 0)
            ]
        );
    }

    #[test]
    fn earlier_fragment_is_the_first_side() {
        let top_level = BODY.replace("\n    ", "\n");
        let text = format!("{}\n\ndef later(items, limit):\n{BODY}", &top_level[4..]);
        assert_eq!(clone_lines(&text), [((1, 8), (12, 19), 0)]);
    }

    fn candidates_of(text: &str, ids: &[u32]) -> Vec<(usize, usize, usize)> {
        let (mut forest, mut sources) = (Forest::default(), Sources::default());
        sources
            .add_file(&mut forest, &LANGUAGES[0], "t.py".into(), text.to_owned())
            .unwrap();
        assert_eq!(sources.stmts.len(), ids.len());
        let thresholds = Thresholds {
            size_threshold: 2,
            ..THRESHOLDS
        };
        candidates(ids, &sources, |range| range.len() as u32, &thresholds)
    }

    #[test]
    fn candidate_is_the_longest_run_only() {
        // Statements: body of f (0..3), body of g (3..6), then f and g themselves.
        let text = "def f():\n    a\n    b\n    c\ndef g():\n    a\n    b\n    c\n";
        assert_eq!(candidates_of(text, &[1, 2, 3, 1, 2, 3, 8, 9]), [(0, 3, 3)]);
    }

    #[test]
    fn candidate_sides_do_not_overlap() {
        assert_eq!(candidates_of("a\na\na\na\n", &[5, 5, 5, 5]), [(0, 2, 2)]);
        assert_eq!(
            candidates_of("z\na\na\na\na\n", &[9, 5, 5, 5, 5]),
            [(1, 3, 2)]
        );
    }

    #[test]
    fn run_at_a_sequence_start_has_no_earlier_pair() {
        // Body of f (0..3) ends with the cluster that precedes "a" inside f.
        let text = "def f():\n    b\n    a\n    b\ndef g():\n    a\n    b\n";
        assert_eq!(candidates_of(text, &[2, 1, 2, 1, 2, 8, 9]), [(1, 3, 2)]);
    }

    #[test]
    fn unrelated_code_is_no_clone() {
        let text = format!(
            "def first(items, limit):\n{BODY}\n\ndef other(path):\n    with open(path) as handle:\n        return [line.strip() for line in handle if line]\n"
        );
        assert_eq!(clone_lines(&text), []);
    }

    #[test]
    fn repeated_block_does_not_pair_with_itself() {
        let text = "a = compute(first, second, third, fourth)\n".repeat(4);
        for (a, b, _) in clone_lines(&text) {
            assert!(a.1 < b.0, "{a:?} overlaps {b:?}");
        }
    }
}
