//! A design test owns one instance. Drop it after the last operation
//! or the first error, even when the next row names the same class.

use super::{arg, int, ints, list, text, Reference};
use hashlink::LinkedHashMap;
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

pub(super) fn references() -> impl Iterator<Item = Reference> {
    [
        ("min-stack", "MinStack"),
        ("time-based-key-value-store", "TimeMap"),
        ("lru-cache", "LRUCache"),
        ("implement-trie-prefix-tree", "Trie"),
        (
            "design-add-and-search-words-data-structure",
            "WordDictionary",
        ),
        ("kth-largest-in-stream", "KthLargest"),
        ("design-twitter", "Twitter"),
        ("median-of-stream", "MedianFinder"),
        ("detect-squares", "DetectSquares"),
    ]
    .into_iter()
    .map(|(id, function)| Reference {
        id,
        function,
        check: |_| Err("design test requires operations".into()),
        time: None,
        wrong_class: None,
    })
}

pub(super) fn run(function: &str, ops: &Value, args: &Value) -> Result<Value, String> {
    let ops = list(ops)?;
    let args = list(args)?;
    if ops.len() != args.len() || ops.first().and_then(Value::as_str) != Some(function) {
        return Err("invalid operation sequence".into());
    }
    let mut instance = Instance::new(function, list(&args[0])?)?;
    let mut results = vec![Value::Null];
    for (op, row) in ops[1..].iter().zip(&args[1..]) {
        results.push(instance.call(op.as_str().ok_or("invalid operation")?, list(row)?)?);
    }
    Ok(Value::Array(results))
}

#[derive(Default)]
struct Trie {
    children: HashMap<char, Trie>,
    end: bool,
}

impl Trie {
    fn insert(&mut self, word: &str) {
        let mut node = self;
        for c in word.chars() {
            node = node.children.entry(c).or_default();
        }
        node.end = true;
    }
    fn matches(&self, word: &str, wild: bool, prefix: bool) -> bool {
        let mut chars = word.chars();
        match chars.next() {
            None => prefix || self.end,
            Some('.') if wild => self
                .children
                .values()
                .any(|node| node.matches(chars.as_str(), wild, prefix)),
            Some(c) => self
                .children
                .get(&c)
                .is_some_and(|node| node.matches(chars.as_str(), wild, prefix)),
        }
    }
}

#[derive(Default)]
struct Feed {
    following: HashMap<i64, HashSet<i64>>,
    posts: HashMap<i64, Vec<(usize, i64)>>,
    clock: usize,
}

impl Feed {
    fn latest(&self, user: i64) -> Vec<i64> {
        let sources = self
            .following
            .get(&user)
            .into_iter()
            .flatten()
            .copied()
            .chain([user]);
        let mut heap = BinaryHeap::new();
        for id in sources {
            if let Some(posts) = self.posts.get(&id) {
                heap.push((posts[posts.len() - 1], id, posts.len() - 1));
            }
        }
        let mut out = Vec::new();
        while out.len() < 10 {
            let Some(((_, post), id, i)) = heap.pop() else {
                break;
            };
            out.push(post);
            if i > 0 {
                heap.push((self.posts[&id][i - 1], id, i - 1));
            }
        }
        out
    }
}

enum Instance {
    Stack(Vec<(i64, i64)>),
    Times(HashMap<String, Vec<(i64, String)>>),
    Cache(usize, LinkedHashMap<i64, i64>),
    Words { trie: Trie, wild: bool },
    Largest(usize, BinaryHeap<Reverse<i64>>),
    Feed(Feed),
    Median(BinaryHeap<i64>, BinaryHeap<Reverse<i64>>),
    Squares(HashMap<(i64, i64), i64>),
}

impl Instance {
    fn new(name: &str, a: &[Value]) -> Result<Self, String> {
        Ok(match name {
            "MinStack" if a.is_empty() => Self::Stack(Vec::new()),
            "TimeMap" if a.is_empty() => Self::Times(HashMap::new()),
            "LRUCache" if a.len() == 1 => Self::Cache(
                usize::try_from(int(&a[0])?).map_err(|_| "negative capacity")?,
                LinkedHashMap::new(),
            ),
            "Trie" | "WordDictionary" if a.is_empty() => Self::Words {
                trie: Trie::default(),
                wild: name == "WordDictionary",
            },
            "KthLargest" if a.len() == 2 => {
                let k = usize::try_from(int(&a[0])?).map_err(|_| "negative rank")?;
                if k == 0 {
                    return Err("zero rank".into());
                }
                let mut heap: BinaryHeap<_> = ints(&a[1])?.into_iter().map(Reverse).collect();
                while heap.len() > k {
                    heap.pop();
                }
                Self::Largest(k, heap)
            }
            "Twitter" if a.is_empty() => Self::Feed(Feed::default()),
            "MedianFinder" if a.is_empty() => Self::Median(BinaryHeap::new(), BinaryHeap::new()),
            "DetectSquares" if a.is_empty() => Self::Squares(HashMap::new()),
            _ => return Err("invalid constructor".into()),
        })
    }

    fn call(&mut self, op: &str, args: &[Value]) -> Result<Value, String> {
        match (self, op, args) {
            (Self::Stack(stack), "push", [v]) => {
                let v = int(v)?;
                stack.push((v, stack.last().map_or(v, |&(_, m)| m.min(v))));
            }
            (Self::Stack(stack), "pop", []) => {
                stack.pop().ok_or("empty stack")?;
            }
            (Self::Stack(stack), "top" | "get_min", []) => {
                let (top, min) = stack.last().ok_or("empty stack")?;
                return Ok(json!(if op == "top" { top } else { min }));
            }
            (Self::Times(times), "set", [key, v, t]) => times
                .entry(text(key)?)
                .or_default()
                .push((int(t)?, text(v)?)),
            (Self::Times(times), "get", [key, t]) => {
                let t = int(t)?;
                let past = times.get(&text(key)?).and_then(|rows| {
                    let end = rows.partition_point(|(stamp, _)| *stamp <= t);
                    rows[..end].last()
                });
                return Ok(json!(past.map_or("", |(_, v)| v.as_str())));
            }
            (Self::Cache(cap, cache), "put", [key, v]) => {
                cache.insert(int(key)?, int(v)?);
                if cache.len() > *cap {
                    cache.pop_front();
                }
            }
            (Self::Cache(_, cache), "get", [key]) => {
                return Ok(json!(cache.to_back(&int(key)?).copied().unwrap_or(-1)))
            }
            (Self::Words { trie, wild: false }, "insert", [word])
            | (Self::Words { trie, wild: true }, "add_word", [word]) => trie.insert(&text(word)?),
            (Self::Words { trie, wild }, "search", [word]) => {
                return Ok(json!(trie.matches(&text(word)?, *wild, false)))
            }
            (Self::Words { trie, wild: false }, "starts_with", [word]) => {
                return Ok(json!(trie.matches(&text(word)?, false, true)))
            }
            (Self::Largest(k, heap), "add", [v]) => {
                heap.push(Reverse(int(v)?));
                if heap.len() > *k {
                    heap.pop();
                }
                return Ok(json!(heap.peek().unwrap().0));
            }
            (Self::Feed(feed), "post_tweet", [id, post]) => {
                feed.clock += 1;
                feed.posts
                    .entry(int(id)?)
                    .or_default()
                    .push((feed.clock, int(post)?));
            }
            (Self::Feed(feed), "get_news_feed", [id]) => return Ok(json!(feed.latest(int(id)?))),
            (Self::Feed(feed), "follow" | "unfollow", [id, other]) => {
                let (id, other) = (int(id)?, int(other)?);
                let following = feed.following.entry(id).or_default();
                if op == "follow" && id != other {
                    following.insert(other);
                } else {
                    following.remove(&other);
                }
            }
            (Self::Median(low, high), "add_num", [v]) => {
                low.push(int(v)?);
                high.push(Reverse(low.pop().unwrap()));
                if high.len() > low.len() {
                    low.push(high.pop().unwrap().0);
                }
            }
            (Self::Median(low, high), "find_median", []) => {
                let x = *low.peek().ok_or("empty stream")? as f64;
                return Ok(json!(if low.len() == high.len() {
                    (x + high.peek().unwrap().0 as f64) / 2.0
                } else {
                    x
                }));
            }
            (Self::Squares(points), "add" | "count", [point]) => {
                let pair = list(point)?;
                let (x, y) = (int(arg(pair, 0)?)?, int(arg(pair, 1)?)?);
                if op == "add" {
                    *points.entry((x, y)).or_default() += 1;
                } else {
                    let mut total = 0;
                    for (&(px, py), count) in points.iter() {
                        if px != x && x.abs_diff(px) == y.abs_diff(py) {
                            total += count
                                * points.get(&(x, py)).unwrap_or(&0)
                                * points.get(&(px, y)).unwrap_or(&0);
                        }
                    }
                    return Ok(json!(total));
                }
            }
            _ => return Err(format!("invalid operation {op}")),
        }
        Ok(Value::Null)
    }
}
