use std::fmt::Write;
use std::ops::Range;

use crate::antiunify::Unifier;
use crate::detect::ClonePair;
use crate::lang::Sources;
use crate::tree::Forest;

fn location(sources: &Sources, range: &Range<usize>) -> String {
    let (first, last) = (&sources.stmts[range.start], &sources.stmts[range.end - 1]);
    let path = sources.files[first.file as usize].0.display();
    format!("{path}:{}-{}", first.lines.0, last.lines.1)
}

/// One line per pair: `a.py:1-8 b.py:11-18 distance=4 size=22`.
pub fn text(sources: &Sources, pairs: &[ClonePair]) -> String {
    let mut out = String::new();
    for pair in pairs {
        let (a, b) = (location(sources, &pair.a), location(sources, &pair.b));
        writeln!(out, "{a} {b} distance={} size={}", pair.distance, pair.size).unwrap();
    }
    out
}

/// PMD CPD XML, the format CI tools read. `lines` is the larger fragment's line count,
/// `tokens` the pair's size; the code fragment is the first side.
pub fn cpd(forest: &Forest, sources: &Sources, pairs: &[ClonePair]) -> String {
    let mut out = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<pmd-cpd>\n".to_owned();
    for pair in pairs {
        let sides = [&pair.a, &pair.b].map(|range| {
            let (first, last) = (&sources.stmts[range.start], &sources.stmts[range.end - 1]);
            let path = sources.files[first.file as usize].0.display().to_string();
            (path, first.lines.0, last.lines.1 + 1 - first.lines.0)
        });
        let lines = sides[0].2.max(sides[1].2);
        writeln!(
            out,
            "<duplication lines=\"{lines}\" tokens=\"{}\">",
            pair.size
        )
        .unwrap();
        for (path, line, _) in &sides {
            let path = escape(path).replace('"', "&quot;");
            writeln!(out, "<file line=\"{line}\" path=\"{path}\"/>").unwrap();
        }
        // "]]>" would end the CDATA section; split it across two sections.
        let code = whole_lines(forest, sources, &pair.a)
            .0
            .replace("]]>", "]]]]><![CDATA[>");
        writeln!(
            out,
            "<codefragment><![CDATA[{code}]]></codefragment>\n</duplication>"
        )
        .unwrap();
    }
    out + "</pmd-cpd>\n"
}

/// The lines that hold the statements of `range`, and the byte offset where they start.
fn whole_lines<'a>(
    forest: &Forest,
    sources: &'a Sources,
    range: &Range<usize>,
) -> (&'a str, usize) {
    let (first, last) = (&sources.stmts[range.start], &sources.stmts[range.end - 1]);
    let text = &sources.files[first.file as usize].1;
    let (from, to) = (
        forest[first.node].span.0 as usize,
        forest[last.node].span.1 as usize,
    );
    let start = text[..from].rfind('\n').map_or(0, |i| i + 1);
    let end = text[to..].find('\n').map_or(text.len(), |i| to + i);
    (&text[start..end], start)
}

const HEAD: &str = r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>clon report</title>
<style>
body { font: 14px/1.5 system-ui, sans-serif; margin: 2rem; }
section { display: grid; grid-template-columns: 1fr 1fr; gap: 0 1rem; margin-bottom: 2rem; }
h2 { grid-column: 1 / -1; font-size: 1rem; }
figure { margin: 0; min-width: 0; }
figcaption { font-family: monospace; }
pre { overflow-x: auto; padding: .5rem; border: 1px solid #8888; }
mark { color: #000; }
.v0 { background: #ffd666; } .v1 { background: #9fe0a8; } .v2 { background: #9cc9ff; }
.v3 { background: #ffb3b3; } .v4 { background: #d9b8ff; } .v5 { background: #9fe3e3; }
</style>
"#;

/// Both fragments of every pair side by side. Each differing subtree is marked;
/// one colour and number per placeholder, so a renamed variable keeps its mark.
pub fn html(forest: &mut Forest, sources: &Sources, pairs: &[ClonePair]) -> String {
    let mut out = HEAD.to_owned();
    writeln!(out, "<h1>{} clone pairs</h1>", pairs.len()).unwrap();
    for pair in pairs {
        let mut unifier = Unifier::new();
        for (i, j) in pair.a.clone().zip(pair.b.clone()) {
            unifier.unify(forest, sources.stmts[i].node, sources.stmts[j].node, false);
        }
        let left = unifier
            .occurrences
            .iter()
            .map(|&(a, _, k)| (forest[a].span, k));
        let right = unifier
            .occurrences
            .iter()
            .map(|&(_, b, k)| (forest[b].span, k));
        writeln!(
            out,
            "<section><h2>distance {}, size {}</h2>{}{}</section>",
            pair.distance,
            pair.size,
            fragment(forest, sources, &pair.a, left),
            fragment(forest, sources, &pair.b, right),
        )
        .unwrap();
    }
    out
}

fn fragment(
    forest: &Forest,
    sources: &Sources,
    range: &Range<usize>,
    marks: impl Iterator<Item = ((u32, u32), u32)>,
) -> String {
    let (text, offset) = whole_lines(forest, sources, range);
    let mut code = String::new();
    let mut at = 0;
    for ((start, end), k) in marks {
        let (start, end) = (start as usize - offset, end as usize - offset);
        code += &escape(&text[at..start]);
        let marked = escape(&text[start..end]);
        write!(
            code,
            "<mark class=\"v{}\" title=\"?{k}\">{marked}</mark>",
            k % 6
        )
        .unwrap();
        at = end;
    }
    code += &escape(&text[at..]);
    format!(
        "<figure><figcaption>{}</figcaption><pre>{code}</pre></figure>",
        escape(&location(sources, range))
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(all(test, feature = "python"))]
mod tests {
    use super::*;
    use crate::lang::LANGUAGES;

    #[test]
    fn html_marks_the_differences_and_escapes_the_code() {
        let (mut forest, mut sources) = (Forest::default(), Sources::default());
        let source = "x = 0\nif a < limit:\n    use(a)  # c\nif b < limit:\n    use(b)\n";
        sources
            .add_file(&mut forest, &LANGUAGES[0], "t.py".into(), source.to_owned())
            .unwrap();
        let top = sources.seq(sources.stmts.len() - 1);
        let pair = ClonePair {
            a: top.start + 1..top.start + 2,
            b: top.start + 2..top.end,
            distance: 2,
            size: 4,
        };
        assert_eq!(
            text(&sources, std::slice::from_ref(&pair)),
            "t.py:2-3 t.py:4-5 distance=2 size=4\n"
        );
        assert_eq!(
            cpd(&forest, &sources, std::slice::from_ref(&pair)),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<pmd-cpd>\n\
             <duplication lines=\"2\" tokens=\"4\">\n\
             <file line=\"2\" path=\"t.py\"/>\n<file line=\"4\" path=\"t.py\"/>\n\
             <codefragment><![CDATA[if a < limit:\n    use(a)  # c]]></codefragment>\n\
             </duplication>\n</pmd-cpd>\n"
        );
        let page = html(&mut forest, &sources, &[pair]);
        let mark = |name: &str| format!("<mark class=\"v1\" title=\"?1\">{name}</mark>");
        let side = |name: &str, tail: &str| {
            format!(
                "<pre>if {} &lt; limit:\n    use({}){tail}</pre>",
                mark(name),
                mark(name)
            )
        };
        assert!(page.contains(&side("a", "  # c")), "{page}");
        assert!(page.contains(&side("b", "")), "{page}");
    }
}
