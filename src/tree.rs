use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Index;

pub type NodeId = u32;

/// Labels with this bit are placeholders `?k`; interned labels stay below it.
const PLACEHOLDER: u32 = 1 << 31;

pub struct Node {
    pub label: u32,
    pub children: Box<[NodeId]>,
    /// Leaf count. A placeholder counts 1: every subtree it replaces has at least one leaf.
    pub size: u32,
    /// Equal for structurally equal subtrees.
    pub hash: u64,
    /// Byte range in the source file; `(0, 0)` for pattern nodes.
    pub span: (u32, u32),
}

/// Append-only arena for source trees and patterns. Patterns share unchanged source subtrees.
#[derive(Default)]
pub struct Forest {
    nodes: Vec<Node>,
    labels: Vec<String>,
    label_ids: HashMap<String, u32>,
}

impl Index<NodeId> for Forest {
    type Output = Node;
    fn index(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }
}

impl Forest {
    pub fn label(&mut self, text: &str) -> u32 {
        if let Some(&id) = self.label_ids.get(text) {
            return id;
        }
        let id = self.labels.len() as u32;
        self.labels.push(text.to_owned());
        self.label_ids.insert(text.to_owned(), id);
        id
    }

    pub fn add(&mut self, label: u32, children: Vec<NodeId>, span: (u32, u32)) -> NodeId {
        let mut hasher = DefaultHasher::new();
        (label, children.len()).hash(&mut hasher);
        let mut size = 0;
        for &child in &children {
            self[child].hash.hash(&mut hasher);
            size += self[child].size;
        }
        self.nodes.push(Node {
            label,
            children: children.into(),
            size: size.max(1),
            hash: hasher.finish(),
            span,
        });
        self.nodes.len() as NodeId - 1
    }

    pub fn placeholder(&mut self, k: u32) -> NodeId {
        self.add(PLACEHOLDER | k, Vec::new(), (0, 0))
    }

    pub fn is_placeholder(&self, id: NodeId) -> bool {
        self[id].label & PLACEHOLDER != 0
    }

    /// Hash of the d-cap: labels of the top `depth` levels, leaves excluded.
    /// Statements with different d-caps are never compared.
    pub fn cap_hash(&self, id: NodeId, depth: u32) -> u64 {
        let node = &self[id];
        if node.children.is_empty() {
            return 0;
        }
        let mut hasher = DefaultHasher::new();
        node.label.hash(&mut hasher);
        if depth > 1 {
            for &child in &node.children {
                self.cap_hash(child, depth - 1).hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    /// `Add(Name(?1),?2)` form.
    pub fn show(&self, id: NodeId) -> String {
        let node = &self[id];
        if self.is_placeholder(id) {
            return format!("?{}", node.label & !PLACEHOLDER);
        }
        let label = &self.labels[node.label as usize];
        if node.children.is_empty() {
            return label.clone();
        }
        let children: Vec<String> = node.children.iter().map(|&c| self.show(c)).collect();
        format!("{label}({})", children.join(","))
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// Builds a tree from the `show` form.
    pub fn tree(forest: &mut Forest, text: &str) -> NodeId {
        let mut rest = text;
        let id = parse(forest, &mut rest);
        assert!(rest.is_empty(), "trailing input: {rest}");
        id
    }

    fn parse(forest: &mut Forest, rest: &mut &str) -> NodeId {
        let end = rest.find(['(', ',', ')']).unwrap_or(rest.len());
        let label = forest.label(&rest[..end]);
        *rest = &rest[end..];
        let mut children = Vec::new();
        if let Some(inner) = rest.strip_prefix('(') {
            *rest = inner;
            loop {
                children.push(parse(forest, rest));
                let closed = rest.starts_with(')');
                *rest = &rest[1..];
                if closed {
                    break;
                }
            }
        }
        forest.add(label, children, (0, 0))
    }

    #[test]
    fn show_round_trips() {
        let mut forest = Forest::default();
        let text = "Add(Add(Name(i),Name(j)),Name(k))";
        let id = tree(&mut forest, text);
        assert_eq!(forest.show(id), text);
        assert_eq!(forest[id].size, 3);
    }

    #[test]
    fn cap_ignores_what_lies_below_the_depth() {
        let mut forest = Forest::default();
        let a = tree(&mut forest, "Add(Add(Name(i),Name(j)),Name(k))");
        let b = tree(&mut forest, "Add(Add(Const(1),Const(2),Const(3)),Name(n))");
        let c = tree(&mut forest, "Add(Name(i),Name(k))");
        assert_eq!(forest.cap_hash(a, 2), forest.cap_hash(b, 2));
        assert_ne!(forest.cap_hash(a, 2), forest.cap_hash(c, 2));
        assert_eq!(forest.cap_hash(a, 1), forest.cap_hash(c, 1));
    }
}
