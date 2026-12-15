//! Binary search, linked sequences and priority queues.
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

fn search((a, t): (Vec<i64>, i64)) -> i64 {
    a.binary_search(&t).map_or(-1, |i| i as i64)
}
fn search_matrix((a, t): (Vec<Vec<i64>>, i64)) -> bool {
    let i = a.partition_point(|row| row.first().is_some_and(|&v| v <= t));
    i > 0 && a[i - 1].binary_search(&t).is_ok()
}
fn min_eating_speed((a, h): (Vec<i64>, i64)) -> i64 {
    let (mut l, mut r) = (1, *a.iter().max().unwrap());
    while l < r {
        let m = (l + r) / 2;
        if a.iter().map(|v| (v + m - 1) / m).sum::<i64>() <= h {
            r = m
        } else {
            l = m + 1
        }
    }
    l
}
fn pivot(a: &[i64]) -> usize {
    a.partition_point(|v| v > a.last().unwrap())
}
fn find_min((a,): (Vec<i64>,)) -> i64 {
    a[pivot(&a)]
}
fn search_rotated((a, t): (Vec<i64>, i64)) -> i64 {
    let i = pivot(&a);
    a[..i]
        .binary_search(&t)
        .or_else(|_| a[i..].binary_search(&t).map(|j| j + i))
        .map_or(-1, |i| i as i64)
}
fn find_median_sorted_arrays((a, b): (Vec<i64>, Vec<i64>)) -> f64 {
    if a.len() > b.len() {
        return find_median_sorted_arrays((b, a));
    }
    let n = a.len() + b.len();
    let (mut l, mut r) = (0, a.len());
    while l <= r {
        let i = (l + r) / 2;
        let j = n.div_ceil(2) - i;
        let left = |s: &[i64], k: usize| s.get(k.wrapping_sub(1)).copied().unwrap_or(i64::MIN);
        let right = |s: &[i64], k: usize| s.get(k).copied().unwrap_or(i64::MAX);
        if left(&a, i) > right(&b, j) {
            r = i - 1
        } else if left(&b, j) > right(&a, i) {
            l = i + 1
        } else {
            let low = left(&a, i).max(left(&b, j)) as f64;
            return if n % 2 == 1 {
                low
            } else {
                (low + right(&a, i).min(right(&b, j)) as f64) / 2.0
            };
        }
    }
    unreachable!()
}

// The list wire format contains values in traversal order. Use consecutive
// storage so dropping a 200,000-node input never recurses down the stack.
#[derive(Serialize, Deserialize)]
struct List {
    list: Vec<i64>,
}
fn chain(n: usize) -> List {
    List {
        list: (1..=n as i64).collect(),
    }
}
fn reverse_list((mut a,): (List,)) -> List {
    a.list.reverse();
    a
}
fn merge_two_lists((a, b): (List, List)) -> List {
    merge_k_lists(vec![a, b])
}
fn reorder_list((a,): (List,)) -> List {
    let mut it = a.list.into_iter();
    let mut list = vec![];
    while let Some(v) = it.next() {
        list.push(v);
        list.extend(it.next_back())
    }
    List { list }
}
fn remove_nth_from_end((mut a, n): (List, usize)) -> List {
    a.list.remove(a.list.len() - n);
    a
}
type RandomList = Vec<(i64, Option<usize>)>;
fn copy_random_encoded((a,): (RandomList,)) -> RandomList {
    // Random links are arena indices, so they resolve inside the new allocation.
    a.clone()
}
fn add_two_numbers((a, b): (List, List)) -> List {
    let mut list = vec![];
    let mut carry = 0;
    for i in 0..a.list.len().max(b.list.len()) {
        carry += a.list.get(i).unwrap_or(&0) + b.list.get(i).unwrap_or(&0);
        list.push(carry % 10);
        carry /= 10;
    }
    if carry > 0 {
        list.push(carry)
    }
    List { list }
}
fn has_cycle_from((values, pos): (Vec<i64>, i64)) -> bool {
    let next = |i: usize| {
        if i + 1 < values.len() {
            Some(i + 1)
        } else {
            usize::try_from(pos).ok()
        }
    };
    let mut slow = 0;
    let mut fast = 0;
    while let Some(j) = next(fast).and_then(next) {
        fast = j;
        slow = next(slow).unwrap();
        if fast == slow {
            return true;
        }
    }
    false
}
fn find_duplicate((a,): (Vec<usize>,)) -> usize {
    let (mut slow, mut fast) = (a[0], a[a[0]]);
    while slow != fast {
        slow = a[slow];
        fast = a[a[fast]]
    }
    slow = 0;
    while slow != fast {
        slow = a[slow];
        fast = a[fast]
    }
    slow
}
fn merge_k_lists(lists: Vec<List>) -> List {
    let mut heap = BinaryHeap::new();
    let mut streams: Vec<_> = lists.into_iter().map(|l| l.list.into_iter()).collect();
    for (i, it) in streams.iter_mut().enumerate() {
        if let Some(v) = it.next() {
            heap.push(Reverse((v, i)))
        }
    }
    let mut list = vec![];
    while let Some(Reverse((v, i))) = heap.pop() {
        list.push(v);
        if let Some(w) = streams[i].next() {
            heap.push(Reverse((w, i)))
        }
    }
    List { list }
}
fn reverse_k_group((mut a, k): (List, usize)) -> List {
    for group in a.list.chunks_exact_mut(k) {
        group.reverse()
    }
    a
}
fn last_stone_weight((a,): (Vec<i64>,)) -> i64 {
    let mut heap = BinaryHeap::from(a);
    while let Some(x) = heap.pop() {
        let Some(y) = heap.pop() else { return x };
        if x != y {
            heap.push(x - y)
        }
    }
    0
}
fn k_closest((mut a, k): (Vec<[i64; 2]>, usize)) -> Vec<[i64; 2]> {
    if k < a.len() {
        a.select_nth_unstable_by_key(k, |[x, y]| x * x + y * y);
        a.truncate(k)
    }
    a
}
fn find_kth_largest((mut a, k): (Vec<i64>, usize)) -> i64 {
    let i = a.len() - k;
    *a.select_nth_unstable(i).1
}
fn least_interval((tasks, n): (Vec<char>, usize)) -> usize {
    let mut freq = HashMap::new();
    for &c in &tasks {
        *freq.entry(c).or_insert(0usize) += 1
    }
    let Some(&m) = freq.values().max() else {
        return 0;
    };
    tasks
        .len()
        .max((m - 1) * (n + 1) + freq.values().filter(|&&x| x == m).count())
}

pub(super) fn references() -> Vec<super::Reference> {
    vec![
        case!("binary-search", search),
        case!("search-a-2d-matrix", search_matrix),
        case!("koko-eating-bananas", min_eating_speed),
        case!("find-minimum-in-rotated-sorted-array", find_min),
        case!("search-in-rotated-sorted-array", search_rotated),
        case!("median-of-two-sorted-arrays", find_median_sorted_arrays),
        case!("reverse-linked-list", reverse_list, |n| (chain(n),)),
        case!("merge-two-sorted-lists", merge_two_lists, |n| (
            List {
                list: (1..=n as i64).map(|i| 2 * i).collect()
            },
            List {
                list: (1..=n as i64).map(|i| 2 * i + 1).collect()
            }
        )),
        case!("reorder-list", reorder_list, |n| (chain(n),)),
        case!(
            "remove-nth-node-from-end-of-list",
            remove_nth_from_end,
            |n| (chain(n), n / 2)
        ),
        case!("copy-list-with-random-pointer", copy_random_encoded, |n| (
            (0..n).map(|i| (i as i64, Some(i * 7 % n))).collect(),
        )),
        case!("add-two-numbers", add_two_numbers, |n| (
            List { list: vec![9; n] },
            List { list: vec![1; n] }
        )),
        case!("linked-list-cycle", has_cycle_from, |n| (
            (0..n as i64).collect(),
            (n / 2) as i64
        )),
        case!("find-the-duplicate-number", find_duplicate, |n| ((1..=n)
            .chain([n / 2])
            .collect(),)),
        case!("merge-k-sorted-lists", merge_k_lists, |n| (0..10)
            .map(|k| List {
                list: (1..=n as i64 / 10).map(|v| 10 * v + k).collect()
            })
            .collect()),
        case!("reverse-nodes-in-k-group", reverse_k_group, |n| (
            chain(n),
            3
        )),
        case!("last-stone-weight", last_stone_weight, |n| ((0..n as i64)
            .map(|i| i * 7919 % 1000 + 1)
            .collect(),)),
        case!("k-closest-points", k_closest, |n| (
            (0..n as i64)
                .map(|i| [i * 31 % 1000 - 500, i * 17 % 1000 - 500])
                .collect(),
            10
        )),
        case!("kth-largest-in-array", find_kth_largest, |n| (
            (0..n as i64).map(|i| i * 7919 % 100003).collect(),
            50
        )),
        case!("task-scheduler", least_interval, |n| (
            (0..n).map(|i| (65 + (i % 26) as u8) as char).collect(),
            3
        )),
    ]
}
