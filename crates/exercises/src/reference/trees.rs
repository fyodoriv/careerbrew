//! Level-order wire values become a tree before timing starts.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

#[derive(Serialize, Deserialize)]
struct Levels {
    tree: Vec<Option<i64>>,
}
#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(from = "Levels", into = "Levels")]
struct Tree(Option<Box<Node>>);
#[derive(PartialEq, Clone)]
struct Node {
    v: i64,
    left: Tree,
    right: Tree,
}
impl Tree {
    fn new(v: i64, left: Self, right: Self) -> Self {
        Self(Some(Box::new(Node { v, left, right })))
    }
    fn leaf(v: i64) -> Self {
        Self::new(v, Self(None), Self(None))
    }
    fn node(&self) -> Option<&Node> {
        self.0.as_deref()
    }
}
impl From<Levels> for Tree {
    fn from(input: Levels) -> Self {
        let mut root = Tree(None);
        let mut q = VecDeque::from([&mut root]);
        for v in input.tree {
            let Some(slot) = q.pop_front() else { break };
            if let Some(v) = v {
                *slot = Tree::leaf(v);
                let p = slot.0.as_mut().unwrap();
                q.push_back(&mut p.left);
                q.push_back(&mut p.right)
            }
        }
        root
    }
}
impl From<Tree> for Levels {
    fn from(root: Tree) -> Self {
        let mut tree = vec![];
        let mut q = VecDeque::from([root]);
        while let Some(t) = q.pop_front() {
            tree.push(t.0.map(|p| {
                q.extend([p.left, p.right]);
                p.v
            }))
        }
        while tree.last() == Some(&None) {
            tree.pop();
        }
        Self { tree }
    }
}
fn balanced(lo: usize, hi: usize) -> Tree {
    if lo > hi {
        return Tree(None);
    }
    let m = (lo + hi) / 2;
    Tree::new(m as i64, balanced(lo, m - 1), balanced(m + 1, hi))
}
fn invert_tree((mut root,): (Tree,)) -> Tree {
    fn visit(t: &mut Tree) {
        if let Some(p) = &mut t.0 {
            std::mem::swap(&mut p.left, &mut p.right);
            visit(&mut p.left);
            visit(&mut p.right)
        }
    }
    visit(&mut root);
    root
}
fn height(t: &Tree, visit: &mut impl FnMut(usize, usize)) -> usize {
    let Some(p) = t.node() else { return 0 };
    let l = height(&p.left, visit);
    let r = height(&p.right, visit);
    visit(l, r);
    1 + l.max(r)
}
fn max_depth((t,): (Tree,)) -> usize {
    height(&t, &mut |_, _| {})
}
fn diameter((t,): (Tree,)) -> usize {
    let mut d = 0;
    height(&t, &mut |l, r| d = d.max(l + r));
    d
}
fn is_balanced((t,): (Tree,)) -> bool {
    let mut ok = true;
    height(&t, &mut |l, r| ok &= l.abs_diff(r) <= 1);
    ok
}
fn is_same_tree((a, b): (Tree, Tree)) -> bool {
    a == b
}
fn is_subtree((a, b): (Tree, Tree)) -> bool {
    fn contains(t: &Tree, b: &Tree) -> bool {
        t == b
            || t.node()
                .is_some_and(|p| contains(&p.left, b) || contains(&p.right, b))
    }
    b.0.is_none() || contains(&a, &b)
}
fn lca_bst(t: &Tree, a: i64, b: i64) -> Option<i64> {
    let mut cur = t.node();
    while let Some(p) = cur {
        cur = if p.v > a.max(b) {
            p.left.node()
        } else if p.v < a.min(b) {
            p.right.node()
        } else {
            return Some(p.v);
        }
    }
    None
}
type Lookup = fn(&Tree, i64, i64) -> Option<i64>;

fn check_lookup(args: &[serde_json::Value], lookup: Lookup) -> Result<serde_json::Value, String> {
    let (tree, a, b): (Tree, i64, i64) =
        serde_json::from_value(serde_json::Value::Array(args.to_vec()))
            .map_err(|e| e.to_string())?;
    Ok(serde_json::json!(lookup(&tree, a, b)))
}

// Dropping an owned tree takes linear time. Borrow the inputs so teardown
// never counts as part of a logarithmic search.
fn time_lookup(n: i64, k: usize, lookup: Lookup) -> f64 {
    let batch: Vec<_> = (0..k).map(|_| balanced(1, n as usize)).collect();
    let start = super::cpu_ms();
    for tree in &batch {
        std::hint::black_box(lookup(std::hint::black_box(tree), 1, 2));
    }
    (super::cpu_ms() - start) / k as f64
}

fn full_walk(t: &Tree, a: i64, b: i64) -> Option<i64> {
    let mut values = Vec::new();
    inorder(t, &mut |v| {
        values.push(v);
        true
    });
    std::hint::black_box(values);
    lca_bst(t, a, b)
}

fn level_order((t,): (Tree,)) -> Vec<Vec<i64>> {
    let mut q: VecDeque<_> = t.node().into_iter().collect();
    let mut out = vec![];
    while !q.is_empty() {
        let mut level = vec![];
        for _ in 0..q.len() {
            let p = q.pop_front().unwrap();
            level.push(p.v);
            q.extend(p.left.node());
            q.extend(p.right.node())
        }
        out.push(level)
    }
    out
}
fn right_side_view(t: (Tree,)) -> Vec<i64> {
    level_order(t)
        .into_iter()
        .filter_map(|mut row| row.pop())
        .collect()
}
fn good_nodes((t,): (Tree,)) -> usize {
    fn count(t: &Tree, high: i64) -> usize {
        t.node().map_or(0, |p| {
            usize::from(p.v >= high)
                + count(&p.left, high.max(p.v))
                + count(&p.right, high.max(p.v))
        })
    }
    count(&t, i64::MIN)
}
fn inorder(t: &Tree, visit: &mut impl FnMut(i64) -> bool) -> bool {
    t.node()
        .is_none_or(|p| inorder(&p.left, visit) && visit(p.v) && inorder(&p.right, visit))
}
fn is_valid_bst((t,): (Tree,)) -> bool {
    let mut prev = None;
    inorder(&t, &mut |v| prev.replace(v).is_none_or(|last| last < v))
}
fn kth_smallest((t, mut k): (Tree, usize)) -> Option<i64> {
    let mut answer = None;
    inorder(&t, &mut |v| {
        k -= 1;
        if k == 0 {
            answer = Some(v)
        }
        k != 0
    });
    answer
}
fn traversals(n: usize) -> (Vec<i64>, Vec<i64>) {
    fn walk(lo: usize, end: usize, pre: &mut Vec<i64>) {
        if lo < end {
            let m = (lo + end - 1) / 2;
            pre.push(m as i64);
            walk(lo, m, pre);
            walk(m + 1, end, pre)
        }
    }
    let mut pre = vec![];
    walk(0, n, &mut pre);
    (pre, (0..n as i64).collect())
}
fn build_tree((pre, ino): (Vec<i64>, Vec<i64>)) -> Tree {
    let pos = ino.into_iter().enumerate().map(|(i, v)| (v, i)).collect();
    fn build(pre: &[i64], offset: usize, pos: &HashMap<i64, usize>) -> Tree {
        let Some((&v, rest)) = pre.split_first() else {
            return Tree(None);
        };
        let (l, r) = rest.split_at(pos[&v] - offset);
        Tree::new(v, build(l, offset, pos), build(r, pos[&v] + 1, pos))
    }
    build(&pre, 0, &pos)
}
fn max_path_sum((t,): (Tree,)) -> i64 {
    fn gain(t: &Tree, best: &mut i64) -> i64 {
        let Some(p) = t.node() else { return 0 };
        let l = gain(&p.left, best).max(0);
        let r = gain(&p.right, best).max(0);
        *best = (*best).max(l + r + p.v);
        p.v + l.max(r)
    }
    let mut best = i64::MIN;
    gain(&t, &mut best);
    best
}
fn roundtrip((t,): (Tree,)) -> Tree {
    Tree::from(Levels::from(t))
}
fn sum_paths((t,): (Tree,)) -> i128 {
    fn sum(t: &Tree, prefix: i128) -> i128 {
        let Some(p) = t.node() else { return 0 };
        let x = prefix * 10 + i128::from(p.v);
        if p.left.0.is_none() && p.right.0.is_none() {
            x
        } else {
            sum(&p.left, x) + sum(&p.right, x)
        }
    }
    sum(&t, 0)
}

pub(super) fn references() -> Vec<super::Reference> {
    vec![
        case!("invert-binary-tree", invert_tree, |n| (balanced(1, n),)),
        case!("maximum-depth-of-binary-tree", max_depth, |n| (balanced(
            1, n
        ),)),
        case!("diameter-of-binary-tree", diameter, |n| (balanced(1, n),)),
        case!("balanced-binary-tree", is_balanced, |n| (balanced(1, n),)),
        case!("same-tree", is_same_tree),
        case!("subtree-of-another-tree", is_subtree),
        super::Reference {
            id: "lowest-common-ancestor-of-a-binary-search-tree",
            function: "lca_bst",
            check: |args| check_lookup(args, lca_bst),
            time: Some(|n, k| time_lookup(n, k, lca_bst)),
            wrong_class: Some(super::WrongClass {
                check: |args| check_lookup(args, full_walk),
                time: |n, k| time_lookup(n, k, full_walk),
            }),
        },
        case!("binary-tree-level-order-traversal", level_order, |n| (
            balanced(1, n),
        )),
        case!("binary-tree-right-side-view", right_side_view, |n| (
            balanced(1, n),
        )),
        case!("count-good-nodes-in-binary-tree", good_nodes, |n| (
            balanced(1, n),
        )),
        case!("validate-binary-search-tree", is_valid_bst, |n| (balanced(
            1, n
        ),)),
        case!("kth-smallest-element-in-a-bst", kth_smallest, |n| (
            balanced(1, n),
            n
        )),
        case!(
            "construct-binary-tree-from-preorder-and-inorder-traversal",
            build_tree,
            |n| traversals(n)
        ),
        case!("binary-tree-maximum-path-sum", max_path_sum, |n| (
            balanced(1, n),
        )),
        case!("serialize-and-deserialize-binary-tree", roundtrip, |n| (
            balanced(1, n),
        )),
        case!("sum-root-to-leaf-numbers", sum_paths, |n| (Tree::from(
            Levels {
                tree: (0..n).map(|i| Some((i % 10) as i64)).collect()
            }
        ),)),
    ]
}
