use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::tree::{Forest, NodeId};

/// One language: a tree-sitter grammar plus the node kinds the detector must know.
pub struct LangSpec {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
    pub grammar: fn() -> tree_sitter::Language,
    /// Kinds whose named children form a statement sequence.
    pub block_kinds: &'static [&'static str],
    /// Kinds kept as one leaf holding their source text.
    pub atomic_kinds: &'static [&'static str],
    /// Statement kinds left out of statement sequences; their neighbours become adjacent.
    pub skipped_kinds: &'static [&'static str],
}

pub const LANGUAGES: &[LangSpec] = &[
    #[cfg(feature = "python")]
    LangSpec {
        name: "python",
        extensions: &["py"],
        grammar: || tree_sitter_python::LANGUAGE.into(),
        block_kinds: &["module", "block"],
        atomic_kinds: &["string"],
        // Import blocks repeat across files without being duplicated logic.
        skipped_kinds: &[
            "import_statement",
            "import_from_statement",
            "future_import_statement",
        ],
    },
];

pub fn for_path(path: &Path) -> Option<&'static LangSpec> {
    let extension = path.extension()?.to_str()?;
    LANGUAGES
        .iter()
        .find(|spec| spec.extensions.contains(&extension))
}

pub struct Stmt {
    pub node: NodeId,
    pub file: u32,
    /// First and last line, 1-based.
    pub lines: (u32, u32),
    /// Index of the statement sequence that holds this statement.
    seq: u32,
}

/// The file and line span of a fragment: a range of statements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lines {
    pub file: u32,
    /// First and last line, 1-based.
    pub first: u32,
    pub last: u32,
}

impl Lines {
    pub fn count(&self) -> u32 {
        self.last + 1 - self.first
    }

    pub fn overlaps(&self, other: &Lines) -> bool {
        self.file == other.file && self.first <= other.last && other.first <= self.last
    }
}

/// Parsed input. `stmts` is flat; every statement sequence is one contiguous range of it.
#[derive(Default)]
pub struct Sources {
    pub files: Vec<(PathBuf, String)>,
    pub stmts: Vec<Stmt>,
    seqs: Vec<Range<usize>>,
}

impl Sources {
    /// Range of the statement sequence that holds statement `i`.
    pub fn seq(&self, i: usize) -> Range<usize> {
        self.seqs[self.stmts[i].seq as usize].clone()
    }

    /// File and line span of the statements in `range`, which must not be empty.
    pub fn lines(&self, range: &Range<usize>) -> Lines {
        let (first, last) = (&self.stmts[range.start], &self.stmts[range.end - 1]);
        Lines {
            file: first.file,
            first: first.lines.0,
            last: last.lines.1,
        }
    }

    pub fn add_file(
        &mut self,
        forest: &mut Forest,
        spec: &LangSpec,
        path: PathBuf,
        text: String,
    ) -> Result<(), String> {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&(spec.grammar)())
            .map_err(|e| e.to_string())?;
        let tree = parser.parse(&text, None).ok_or("parser gave no tree")?;
        if tree.root_node().has_error() {
            return Err(format!("not valid {} syntax", spec.name));
        }
        let file = self.files.len() as u32;
        Converter {
            spec,
            text: &text,
            file,
            forest,
            sources: self,
        }
        .convert(tree.root_node());
        self.files.push((path, text));
        Ok(())
    }
}

struct Converter<'a> {
    spec: &'a LangSpec,
    text: &'a str,
    file: u32,
    forest: &'a mut Forest,
    sources: &'a mut Sources,
}

impl Converter<'_> {
    /// Named children become children. Anonymous tokens (operators, keywords) join the
    /// label, so `a + b` and `a - b` differ at the node. A node left without children
    /// gets its source text as one leaf.
    fn convert(&mut self, node: tree_sitter::Node) -> NodeId {
        let mut label = node.kind().to_owned();
        let mut children = Vec::new();
        let is_block = self.spec.block_kinds.contains(&node.kind());
        let mut stmts = Vec::new();
        if !self.spec.atomic_kinds.contains(&node.kind()) {
            for i in 0..node.child_count() {
                let child = node.child(i).expect("index below child_count");
                if child.is_extra() {
                    continue;
                }
                if !child.is_named() {
                    label.push(' ');
                    label.push_str(child.kind());
                    continue;
                }
                let id = self.convert(child);
                children.push(id);
                if is_block && !self.spec.skipped_kinds.contains(&child.kind()) {
                    let rows = (
                        child.start_position().row as u32 + 1,
                        child.end_position().row as u32 + 1,
                    );
                    stmts.push((id, rows));
                }
            }
        }
        let span = (node.start_byte() as u32, node.end_byte() as u32);
        if children.is_empty() {
            let text = self.forest.label(&self.text[node.byte_range()]);
            children.push(self.forest.add(text, Vec::new(), span));
        } else if is_block {
            let start = self.sources.stmts.len();
            let (file, seq) = (self.file, self.sources.seqs.len() as u32);
            let members = stmts.into_iter().map(|(node, lines)| Stmt {
                node,
                file,
                lines,
                seq,
            });
            self.sources.stmts.extend(members);
            self.sources.seqs.push(start..self.sources.stmts.len());
        }
        let label = self.forest.label(&label);
        self.forest.add(label, children, span)
    }
}

#[cfg(all(test, feature = "python"))]
mod tests {
    use super::*;

    fn parse(text: &str) -> (Forest, Sources) {
        let (mut forest, mut sources) = (Forest::default(), Sources::default());
        sources
            .add_file(&mut forest, &LANGUAGES[0], "t.py".into(), text.to_owned())
            .unwrap();
        (forest, sources)
    }

    #[test]
    fn operators_join_the_label_and_comments_vanish() {
        let (forest, sources) = parse("x = a + 1  # note\n");
        assert_eq!(
            forest.show(sources.stmts[0].node),
            "expression_statement(assignment =(identifier(x),binary_operator +(identifier(a),integer(1))))"
        );
    }

    #[test]
    fn every_block_is_one_contiguous_sequence() {
        let (_, sources) = parse("def f():\n    a = 1\n    return a\n\nb = 2\n");
        let lines: Vec<_> = sources.stmts.iter().map(|s| s.lines).collect();
        assert_eq!(lines, [(2, 2), (3, 3), (1, 3), (5, 5)]);
        assert_eq!(sources.seq(1), 0..2);
        assert_eq!(sources.seq(3), 2..4);
    }

    #[test]
    fn extension_selects_the_language() {
        assert_eq!(
            for_path(Path::new("a/b.py")).map(|spec| spec.name),
            Some("python")
        );
        assert!(for_path(Path::new("a/b.txt")).is_none());
        assert!(for_path(Path::new("py")).is_none());
    }

    #[test]
    fn imports_are_no_statements() {
        let (_, sources) = parse("import os\nfrom a import b\nx = 1\n");
        let lines: Vec<_> = sources.stmts.iter().map(|s| s.lines).collect();
        assert_eq!(lines, [(3, 3)]);
    }

    #[test]
    fn syntax_errors_reject_the_file() {
        let (mut forest, mut sources) = (Forest::default(), Sources::default());
        let result = sources.add_file(
            &mut forest,
            &LANGUAGES[0],
            "t.py".into(),
            "def f(:\n".to_owned(),
        );
        assert!(result.is_err());
        assert!(sources.files.is_empty() && sources.stmts.is_empty());
    }
}
