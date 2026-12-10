//! The Placement Tree (#564; docs/protocol/automation-endpoint.md): what a
//! frontend drew where. The frontend walks its annotated boxes after layout
//! and gives them parents first, each with the index of its nearest
//! annotated ancestor; [`nest`] makes the tree. Only leaf panels are drawn as
//! boxes, so [`nest_panels`] puts a workspace's under the splits its
//! Semantic Tree node has.
use std::collections::HashMap;

use super::{Bounds, Kind, Node, State};

/// One annotated box: its node, without children, and its parent's index
/// in the walk, `None` for a root.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub node: Node,
    pub parent: Option<usize>,
}

/// A walk that doesn't make a tree: a parent that doesn't come before its
/// child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

/// The walk's nodes, each under its parent, in walk order.
pub fn nest(placed: Vec<Placed>) -> Result<Vec<Node>, Malformed> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); placed.len()];
    let mut roots = Vec::new();
    for (index, p) in placed.iter().enumerate() {
        match p.parent {
            Some(parent) if parent < index => children[parent].push(index),
            Some(_) => return Err(Malformed),
            None => roots.push(index),
        }
    }
    let mut nodes: Vec<Option<Node>> = placed.into_iter().map(|p| Some(p.node)).collect();
    // Children come after their parents, so building from the end finds
    // every child complete.
    for index in (0..nodes.len()).rev() {
        let kids: Vec<Node> = children[index].iter().filter_map(|&child| nodes[child].take()).collect();
        if let Some(node) = nodes[index].as_mut() {
            node.children = kids;
        }
    }
    Ok(roots.into_iter().filter_map(|root| nodes[root].take()).collect())
}

/// The tab strip of the panel `panel`: `<panel>/tabs`.
pub fn tab_strip_id(panel: &str) -> String {
    format!("{panel}/tabs")
}

/// `workspace`'s placed panels under the splits of `semantic`, its Semantic
/// Tree node. A split is bounded by what it holds of them, and visible when
/// any of them is; one holding none of them is left out. Each tab strip goes
/// under its panel, whose bounds take it in. Panels the Semantic Tree
/// doesn't have stay where they were.
pub fn nest_panels(workspace: &mut Node, semantic: &Node) {
    let mut panels: HashMap<String, Node> = HashMap::new();
    let mut strips = Vec::new();
    let mut order = Vec::new();
    for child in std::mem::take(&mut workspace.children) {
        match child.kind {
            Kind::Panel => {
                order.push(Slot::Panel(child.id.clone()));
                panels.insert(child.id.clone(), child);
            }
            Kind::TabStrip => strips.push(child),
            _ => order.push(Slot::Other(child)),
        }
    }
    for strip in strips {
        let owner = strip.id.strip_suffix("/tabs").and_then(|panel| panels.get_mut(panel));
        match owner {
            Some(panel) => {
                if let (Some(bounds), Some(strip)) = (panel.bounds, strip.bounds) {
                    panel.bounds = Some(bounds.union(strip));
                }
                panel.children.insert(0, strip);
            }
            None => order.push(Slot::Other(strip)),
        }
    }
    let trees: Vec<Node> = semantic.children.iter().filter(|n| n.kind == Kind::Panel).filter_map(|n| split(n, &mut panels)).collect();
    let mut trees = Some(trees);
    for slot in order {
        match slot {
            Slot::Other(node) => workspace.children.push(node),
            Slot::Panel(id) => {
                // The panel trees go where the first panel was drawn.
                if let Some(trees) = trees.take() {
                    workspace.children.extend(trees);
                }
                if let Some(panel) = panels.remove(&id) {
                    workspace.children.push(panel);
                }
            }
        }
    }
}

enum Slot {
    Panel(String),
    Other(Node),
}

/// The placed panel `semantic` names, or the split it is holding what is
/// placed of its children; `None` when none of it is placed.
fn split(semantic: &Node, placed: &mut HashMap<String, Node>) -> Option<Node> {
    if let Some(panel) = placed.remove(&semantic.id) {
        return Some(panel);
    }
    let children: Vec<Node> = semantic.children.iter().filter(|n| n.kind == Kind::Panel).filter_map(|n| split(n, placed)).collect();
    if children.is_empty() {
        return None;
    }
    let mut node = Node::new(semantic.id.clone(), Kind::Panel);
    node.durable = semantic.durable;
    node.props.split = semantic.props.split;
    node.props.weights = semantic.props.weights.clone();
    node.bounds = children.iter().filter_map(|child| child.bounds).reduce(Bounds::union);
    if children.iter().any(|child| child.state.contains(&State::Visible)) {
        node.state.push(State::Visible);
    }
    node.children = children;
    Some(node)
}

/// `node` and everything under it, without bounds: what a window in a
/// camera flight reports.
pub fn strip_bounds(node: &mut Node) {
    node.visit_mut(&mut |node| node.bounds = None);
}

#[cfg(test)]
mod tests;
