use std::ops::Range;

use crate::antiunify::Unifier;
use crate::cluster::cluster;
use crate::lang::{Lines, Sources};
use crate::tree::{Forest, NodeId};

#[derive(clap::Args)]
pub struct Thresholds {
    /// Report a pair only if its anti-unification distance is below this
    #[arg(long, default_value_t = 9)]
    pub distance_threshold: u32,
    /// Report a pair only if the leaves of its statement patterns number at least this; a placeholder counts one
    #[arg(long, default_value_t = 20)]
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

/// Two statement ranges of `Sources::stmts` with equal length; `a` lies before `b`
/// by file and line. `size` sums the pattern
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

    let mut pairs = Vec::new();
    for (p, q, len) in candidates(
        &clusters.of_stmt,
        sources,
        |r| size(&r),
        |a, b| {
            let mut unifier = Unifier::within(thresholds.distance_threshold);
            unifier.measure(forest, nodes[a], nodes[b]);
            unifier.distance() >= thresholds.distance_threshold
        },
        thresholds,
    ) {
        // Longest window from each start that stays below the distance threshold.
        // Distance only grows with the window, so a window that ends no later than
        // an earlier one lies inside it.
        let mut reach = 0;
        for start in 0..len {
            let mut unifier = Unifier::within(thresholds.distance_threshold);
            let (mut end, mut distance) = (start, 0);
            while end < len {
                unifier.measure(forest, nodes[p + end], nodes[q + end]);
                if unifier.distance() >= thresholds.distance_threshold {
                    break;
                }
                distance = unifier.distance();
                end += 1;
            }
            let (a, b) = (p + start..p + end, q + start..q + end);
            if end > reach.max(start)
                && size(&a) >= thresholds.size_threshold
                && sources.lines(&a).count().max(sources.lines(&b).count()) >= thresholds.min_lines
                && !sources.lines(&a).overlaps(&sources.lines(&b))
            {
                let (a, b) = if sources.lines(&b) < sources.lines(&a) {
                    (b, a)
                } else {
                    (a, b)
                };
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
    diverges: impl Fn(usize, usize) -> bool,
    thresholds: &Thresholds,
) -> Vec<(usize, usize, usize)> {
    let suffix = |i: usize| &ids[i..sources.seq(i).end];
    let mut order: Vec<usize> = (0..ids.len()).collect();
    order.sort_unstable_by(|&a, &b| suffix(a).cmp(suffix(b)));
    // lcp[j]: shared prefix length of the suffixes at `order[j]` and `order[j + 1]`.
    let lcp: Vec<usize> = order
        .windows(2)
        .map(|w| {
            suffix(w[0])
                .iter()
                .zip(suffix(w[1]))
                .take_while(|(x, y)| x == y)
                .count()
        })
        .collect();

    let mut found = Vec::new();
    // shortcut: quadratic in the count of suffixes sharing a large-enough prefix,
    // upgrade to LCP-interval enumeration if one repeated block dominates the input.
    for i in 0..order.len() {
        let mut len = usize::MAX;
        for j in i + 1..order.len() {
            len = len.min(lcp[j - 1]);
            if len == 0 || size(order[i]..order[i] + len) < thresholds.size_threshold {
                break;
            }
            let (p, q) = (order[i].min(order[j]), order[i].max(order[j]));
            let (p_seq, q_seq) = (sources.seq(p), sources.seq(q));
            // The pair one statement earlier covers this one. Not when its sides may not
            // overlap, so it ends one statement short, and its first statement differs
            // too much: no window of it reaches the statement this pair adds.
            // shortcut: only the first statement is tested, so a pair whose window
            // stops short for a later statement is still skipped; test the window
            // itself if such clones are missed.
            let cut_short = p_seq == q_seq && len >= q - p;
            if p > p_seq.start
                && q > q_seq.start
                && ids[p - 1] == ids[q - 1]
                && !(cut_short && diverges(p - 1, q - 1))
            {
                continue;
            }
            let len = if cut_short { q - p } else { len };
            if size(p..p + len) >= thresholds.size_threshold {
                found.push((p, q, len));
            }
        }
    }
    found
}

/// Drops a pair when both its sides lie inside the sides of another pair, e.g. two
/// function bodies when the two functions are already reported.
fn drop_nested(pairs: Vec<ClonePair>, sources: &Sources) -> Vec<ClonePair> {
    let spans: Vec<_> = pairs
        .iter()
        .map(|p| (sources.lines(&p.a), sources.lines(&p.b)))
        .collect();
    let inside = |x: Lines, y: Lines| x.file == y.file && x.first >= y.first && x.last <= y.last;
    // shortcut: compares all pairs of results, upgrade to an interval index if reports
    // reach tens of thousands of pairs.
    let nested = |i: usize| {
        let (a, b) = spans[i];
        spans.iter().enumerate().any(|(j, &(c, d))| {
            let covers = (inside(a, c) && inside(b, d)) || (inside(a, d) && inside(b, c));
            covers && (spans[i] != spans[j] || j < i) && i != j
        })
    };
    pairs
        .into_iter()
        .enumerate()
        .filter(|&(i, _)| !nested(i))
        .map(|(_, pair)| pair)
        .collect()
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
            let lines = sources.lines(r);
            (lines.first, lines.last)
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

    #[test]
    fn copy_that_follows_its_own_shifted_pair_is_found() {
        // Lines 2-6 repeat as lines 7-11. Line 1 resembles line 6, so the pair one
        // statement earlier exists, but its sides may not overlap and it ends one
        // statement short.
        let text: String = "abcdefbcdef"
            .chars()
            .map(|c| format!("setup({c}1, {c}2, {c}3)\n"))
            .collect();
        assert_eq!(clone_lines(&text), [((2, 6), (7, 11), 0)]);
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
        candidates(
            ids,
            &sources,
            |range| range.len() as u32,
            |_, _| false,
            &thresholds,
        )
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
    fn block_is_no_clone_of_a_block_nested_in_it() {
        let text = "if flag:\n    if flag:\n        if flag:\n            work()\n";
        let thresholds = Thresholds {
            distance_threshold: 9,
            hashing_depth: 1,
            size_threshold: 1,
            min_lines: 1,
            ..THRESHOLDS
        };
        let (mut forest, mut sources) = (Forest::default(), Sources::default());
        sources
            .add_file(&mut forest, &LANGUAGES[0], "t.py".into(), text.to_owned())
            .unwrap();
        let pairs = detect(&mut forest, &sources, &thresholds);
        for pair in &pairs {
            let (a, b) = (sources.lines(&pair.a), sources.lines(&pair.b));
            assert!(a.last < b.first, "{a:?} overlaps {b:?}");
        }
    }

    #[test]
    fn repeated_block_does_not_pair_with_itself() {
        let text = "a = compute(first, second, third, fourth)\n".repeat(4);
        for (a, b, _) in clone_lines(&text) {
            assert!(a.1 < b.0, "{a:?} overlaps {b:?}");
        }
    }
}
