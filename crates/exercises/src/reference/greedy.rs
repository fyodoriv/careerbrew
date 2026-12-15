//! Greedy, intervals, math, geometry and bit operations.
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
fn max_subarray((a,): (Vec<i64>,)) -> i64 {
    let (mut best, mut end) = (i64::MIN, 0i64);
    for x in a {
        end = end.max(0) + x;
        best = best.max(end)
    }
    best
}
fn can_jump((a,): (Vec<usize>,)) -> bool {
    let mut reach = 0;
    for (i, x) in a.into_iter().enumerate() {
        if i > reach {
            return false;
        }
        reach = reach.max(i + x)
    }
    true
}
fn jump((a,): (Vec<usize>,)) -> usize {
    let (mut end, mut reach, mut steps) = (0, 0, 0);
    for (i, &x) in a.iter().enumerate().take(a.len() - 1) {
        reach = reach.max(i + x);
        if i == end {
            end = reach;
            steps += 1
        }
    }
    steps
}
fn can_complete_circuit((gas, cost): (Vec<i64>, Vec<i64>)) -> i64 {
    let (mut sum, mut tank, mut start) = (0, 0, 0);
    for (i, (g, c)) in gas.into_iter().zip(cost).enumerate() {
        sum += g - c;
        tank += g - c;
        if tank < 0 {
            tank = 0;
            start = i as i64 + 1
        }
    }
    if sum < 0 {
        -1
    } else {
        start
    }
}
fn is_n_straight_hand((a, k): (Vec<i64>, i64)) -> bool {
    let mut counts = BTreeMap::new();
    for x in a {
        *counts.entry(x).or_insert(0) += 1
    }
    while let Some((x, n)) = counts.pop_first() {
        for v in x + 1..x + k {
            let Some(freq) = counts.get_mut(&v) else {
                return false;
            };
            *freq -= n;
            if *freq < 0 {
                return false;
            }
            if *freq == 0 {
                counts.remove(&v);
            }
        }
    }
    true
}
fn merge_triplets((a, t): (Vec<[i64; 3]>, [i64; 3])) -> bool {
    let mut best = [i64::MIN; 3];
    for x in a {
        if (0..3).all(|i| x[i] <= t[i]) {
            for i in 0..3 {
                best[i] = best[i].max(x[i])
            }
        }
    }
    best == t
}
fn partition_labels((s,): (String,)) -> Vec<usize> {
    let last: HashMap<_, _> = s.chars().enumerate().map(|(i, c)| (c, i)).collect();
    let (mut start, mut end) = (0, 0);
    let mut out = vec![];
    for (i, c) in s.chars().enumerate() {
        end = end.max(last[&c]);
        if i == end {
            out.push(i + 1 - start);
            start = i + 1
        }
    }
    out
}
fn check_valid_string((s,): (String,)) -> bool {
    let (mut lo, mut hi) = (0i64, 0);
    for c in s.chars() {
        lo = (lo + if c == '(' { 1 } else { -1 }).max(0);
        hi += if c == ')' { -1 } else { 1 };
        if hi < 0 {
            return false;
        }
    }
    lo == 0
}
type Intervals = Vec<[i64; 2]>;
fn insert((mut a, x): (Intervals, [i64; 2])) -> Intervals {
    let i = a.partition_point(|p| p[0] < x[0]);
    a.insert(i, x);
    coalesce(a)
}
fn merge((mut a,): (Intervals,)) -> Intervals {
    a.sort_unstable();
    coalesce(a)
}
fn coalesce(a: Intervals) -> Intervals {
    let mut out = Intervals::new();
    for [l, r] in a {
        if let Some(last) = out.last_mut().filter(|p| p[1] >= l) {
            last[1] = last[1].max(r)
        } else {
            out.push([l, r])
        }
    }
    out
}
fn erase_overlap_intervals((mut a,): (Intervals,)) -> usize {
    a.sort_unstable_by_key(|p| p[1]);
    let mut end = i64::MIN;
    let mut count = 0;
    for [l, r] in a {
        if l < end {
            count += 1
        } else {
            end = r
        }
    }
    count
}
fn can_attend_meetings((mut a,): (Intervals,)) -> bool {
    a.sort_unstable();
    a.windows(2).all(|p| p[0][1] <= p[1][0])
}
fn min_meeting_rooms((mut a,): (Intervals,)) -> usize {
    a.sort_unstable();
    let mut rooms = BinaryHeap::new();
    for [l, r] in a {
        if rooms.peek().is_some_and(|&Reverse(t)| t <= l) {
            rooms.pop();
        }
        rooms.push(Reverse(r))
    }
    rooms.len()
}
fn min_interval((mut a, q): (Intervals, Vec<i64>)) -> Vec<i64> {
    a.sort_unstable();
    let mut it = a.into_iter().peekable();
    let mut order: Vec<_> = (0..q.len()).collect();
    order.sort_unstable_by_key(|&i| q[i]);
    let mut out = vec![-1; q.len()];
    let mut heap = BinaryHeap::new();
    for i in order {
        while let Some([l, r]) = it.next_if(|p| p[0] <= q[i]) {
            heap.push(Reverse((r - l + 1, r)))
        }
        while let Some(&Reverse((size, r))) = heap.peek() {
            if r >= q[i] {
                out[i] = size;
                break;
            }
            heap.pop();
        }
    }
    out
}
type Grid = Vec<Vec<i64>>;
fn rotate((mut g,): (Grid,)) -> Grid {
    g.reverse();
    for i in 0..g.len() {
        let (top, bottom) = g.split_at_mut(i);
        for (j, row) in top.iter_mut().enumerate() {
            std::mem::swap(&mut row[i], &mut bottom[0][j])
        }
    }
    g
}
fn spiral_order((g,): (Grid,)) -> Vec<i64> {
    let (mut t, mut b, mut l, mut r) = (0, g.len(), 0, g[0].len());
    let mut out = vec![];
    while t < b && l < r {
        out.extend_from_slice(&g[t][l..r]);
        t += 1;
        r -= 1;
        out.extend(g[t..b].iter().map(|row| row[r]));
        if t < b && l < r {
            b -= 1;
            out.extend(g[b][l..r].iter().rev());
            out.extend(g[t..b].iter().rev().map(|row| row[l]));
            l += 1
        }
    }
    out
}
fn set_zeroes((mut g,): (Grid,)) -> Grid {
    let (mut rows, mut cols) = (HashSet::new(), HashSet::new());
    for (i, row) in g.iter().enumerate() {
        for (j, &x) in row.iter().enumerate() {
            if x == 0 {
                rows.insert(i);
                cols.insert(j);
            }
        }
    }
    for (i, row) in g.iter_mut().enumerate() {
        for (j, x) in row.iter_mut().enumerate() {
            if rows.contains(&i) || cols.contains(&j) {
                *x = 0
            }
        }
    }
    g
}
fn is_happy((mut n,): (u64,)) -> bool {
    let mut seen = HashSet::new();
    while n != 1 && seen.insert(n) {
        let mut x = 0;
        while n > 0 {
            x += (n % 10).pow(2);
            n /= 10
        }
        n = x
    }
    n == 1
}
fn plus_one((mut a,): (Vec<u8>,)) -> Vec<u8> {
    for x in a.iter_mut().rev() {
        if *x < 9 {
            *x += 1;
            return a;
        }
        *x = 0
    }
    a.insert(0, 1);
    a
}
fn my_pow((x, n): (f64, i32)) -> f64 {
    x.powi(n)
}
fn multiply((a, b): (String, String)) -> String {
    let mut d = vec![0; a.len() + b.len()];
    for (i, x) in a.bytes().enumerate().rev() {
        for (j, y) in b.bytes().enumerate().rev() {
            let v = (x - b'0') * (y - b'0') + d[i + j + 1];
            d[i + j + 1] = v % 10;
            d[i + j] += v / 10
        }
    }
    let s: String = d
        .into_iter()
        .skip_while(|&v| v == 0)
        .map(|v| char::from(b'0' + v))
        .collect();
    if s.is_empty() {
        "0".into()
    } else {
        s
    }
}
fn single_number((a,): (Vec<i64>,)) -> i64 {
    a.into_iter().fold(0, |a, b| a ^ b)
}
fn hamming_weight((x,): (u32,)) -> u32 {
    x.count_ones()
}
fn count_bits((n,): (usize,)) -> Vec<u32> {
    (0..=n).map(usize::count_ones).collect()
}
fn reverse_bits((x,): (u32,)) -> u32 {
    x.reverse_bits()
}
fn missing_number((a,): (Vec<usize>,)) -> usize {
    a.iter()
        .enumerate()
        .fold(a.len(), |acc, (i, x)| acc ^ i ^ x)
}
fn get_sum((mut a, mut b): (i32, i32)) -> i32 {
    while b != 0 {
        (a, b) = (a ^ b, (a & b) << 1)
    }
    a
}
fn reverse((mut x,): (i64,)) -> i32 {
    let mut v = 0;
    while x != 0 {
        v = v * 10 + x % 10;
        x /= 10
    }
    i32::try_from(v).unwrap_or(0)
}

pub(super) fn references() -> Vec<super::Reference> {
    vec![
        case!("maximum-subarray", max_subarray, |n| ((0..n as i64)
            .map(|i| i * 37 % 21 - 10)
            .collect(),)),
        case!("jump-game", can_jump, |n| (vec![1; n],)),
        case!("jump-game-ii", jump, |n| (vec![2; n],)),
        case!("gas-station", can_complete_circuit, |n| (
            vec![2; n],
            (0..n)
                .map(|i| if i + 1 == n { n as i64 + 5 } else { 1 })
                .collect()
        )),
        case!("hand-of-straights", is_n_straight_hand, |n| (
            (0..n as i64).collect(),
            4
        )),
        case!(
            "merge-triplets-to-form-target-triplet",
            merge_triplets,
            |n| (vec![[1; 3]; n], [2; 3])
        ),
        case!("partition-labels", partition_labels, |n| (
            "abcdefghij".repeat(n / 10),
        )),
        case!("valid-parenthesis-string", check_valid_string, |n| (
            "(*)".repeat(n / 3),
        )),
        case!("insert-interval", insert, |n| (
            (0..n as i64).map(|i| [3 * i, 3 * i + 1]).collect(),
            [n as i64, n as i64 + 5]
        )),
        case!("merge-intervals", merge, |n| ((0..n as i64)
            .map(|i| {
                let x = i * 7919 % n as i64;
                [x, x + 1]
            })
            .collect(),)),
        case!("non-overlapping-intervals", erase_overlap_intervals, |n| (
            (0..n as i64).map(|i| [i, i + 2]).collect(),
        )),
        case!("meeting-rooms", can_attend_meetings, |n| ((0..n as i64)
            .rev()
            .map(|i| [2 * i, 2 * i + 1])
            .collect(),)),
        case!("meeting-rooms-ii", min_meeting_rooms, |n| ((0..n as i64)
            .map(|i| [i, i + 50])
            .collect(),)),
        case!(
            "minimum-interval-to-include-each-query",
            min_interval,
            |n| (
                (0..n as i64).map(|i| [i, i + 10]).collect(),
                (0..n as i64).collect()
            )
        ),
        case!("rotate-image", rotate),
        case!("spiral-matrix", spiral_order),
        case!("set-matrix-zeroes", set_zeroes),
        case!("happy-number", is_happy),
        case!("plus-one", plus_one),
        case!("powx-n", my_pow),
        case!("multiply-strings", multiply),
        case!("single-number", single_number, |n| ((0..n as i64)
            .chain(0..n as i64)
            .chain([-1])
            .collect(),)),
        case!("number-of-1-bits", hamming_weight),
        case!("counting-bits", count_bits, |n| (n,)),
        case!("reverse-bits", reverse_bits),
        case!("missing-number", missing_number, |n| ((0..n).collect(),)),
        case!("sum-of-two-integers", get_sum),
        case!("reverse-integer", reverse),
    ]
}
