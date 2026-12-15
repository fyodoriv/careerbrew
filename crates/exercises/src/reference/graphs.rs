//! Grid traversals, connectivity, shortest paths and ordering.
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};
type Grid = Vec<Vec<i64>>;
type Point = (usize, usize);
type Edges = Vec<[usize; 2]>;
fn square<T>(n: usize, f: impl Fn(usize, usize) -> T) -> Vec<Vec<T>> {
    let s = n.isqrt();
    (0..s).map(|r| (0..s).map(|c| f(r, c)).collect()).collect()
}
fn cells(h: usize, w: usize) -> impl Iterator<Item = Point> {
    (0..h).flat_map(move |r| (0..w).map(move |c| (r, c)))
}
pub(super) fn neighbors((r, c): Point, h: usize, w: usize) -> impl Iterator<Item = Point> {
    [
        (r.wrapping_sub(1), c),
        (r + 1, c),
        (r, c.wrapping_sub(1)),
        (r, c + 1),
    ]
    .into_iter()
    .filter(move |&(i, j)| i < h && j < w)
}
fn islands<T: Copy + Eq>(mut g: Vec<Vec<T>>, land: T, water: T) -> (usize, usize) {
    let (h, w) = (g.len(), g[0].len());
    let (mut count, mut biggest) = (0, 0);
    for (r, c) in cells(h, w) {
        if g[r][c] != land {
            continue;
        }
        count += 1;
        let mut size = 0;
        let mut stack = vec![(r, c)];
        g[r][c] = water;
        while let Some(p) = stack.pop() {
            size += 1;
            for (i, j) in neighbors(p, h, w) {
                if g[i][j] == land {
                    g[i][j] = water;
                    stack.push((i, j))
                }
            }
        }
        biggest = biggest.max(size)
    }
    (count, biggest)
}
fn num_islands((g,): (Vec<Vec<char>>,)) -> usize {
    islands(g, '1', '0').0
}
fn max_area_of_island((g,): (Grid,)) -> usize {
    islands(g, 1, 0).1
}
fn clone_graph((adj,): (EdgesList,)) -> EdgesList {
    // Each neighbor index resolves within the cloned adjacency table.
    adj.clone()
}
type EdgesList = Vec<Vec<usize>>;
fn flood(
    h: usize,
    w: usize,
    start: impl Fn(usize, usize) -> bool,
    step: impl Fn(Point, Point) -> bool,
) -> Vec<Vec<bool>> {
    let mut seen = vec![vec![false; w]; h];
    let mut stack = vec![];
    for (r, c) in cells(h, w) {
        if start(r, c) {
            seen[r][c] = true;
            stack.push((r, c))
        }
    }
    while let Some(p) = stack.pop() {
        for (i, j) in neighbors(p, h, w) {
            if !seen[i][j] && step(p, (i, j)) {
                seen[i][j] = true;
                stack.push((i, j))
            }
        }
    }
    seen
}
fn pacific_atlantic((g,): (Grid,)) -> Vec<Point> {
    let (h, w) = (g.len(), g[0].len());
    let uphill = |(r, c): Point, (i, j): Point| g[i][j] >= g[r][c];
    let a = flood(h, w, |r, c| r == 0 || c == 0, uphill);
    let b = flood(h, w, |r, c| r + 1 == h || c + 1 == w, uphill);
    cells(h, w).filter(|&(i, j)| a[i][j] && b[i][j]).collect()
}
fn solve((mut g,): (Vec<Vec<char>>,)) -> Vec<Vec<char>> {
    let (h, w) = (g.len(), g[0].len());
    let safe = flood(
        h,
        w,
        |r, c| (r == 0 || c == 0 || r + 1 == h || c + 1 == w) && g[r][c] == 'O',
        |_, (i, j)| g[i][j] == 'O',
    );
    for (i, j) in cells(h, w) {
        if !safe[i][j] {
            g[i][j] = 'X'
        }
    }
    g
}
const INF: i64 = i32::MAX as i64;
fn walls_and_gates((mut g,): (Grid,)) -> Grid {
    let (h, w) = (g.len(), g[0].len());
    let mut q: VecDeque<_> = cells(h, w).filter(|&(i, j)| g[i][j] == 0).collect();
    while let Some((r, c)) = q.pop_front() {
        for (i, j) in neighbors((r, c), h, w) {
            if g[i][j] == INF {
                g[i][j] = g[r][c] + 1;
                q.push_back((i, j))
            }
        }
    }
    g
}
fn oranges_rotting((mut g,): (Grid,)) -> i64 {
    for x in g.iter_mut().flatten() {
        *x = match *x {
            2 => 0,
            1 => INF,
            _ => -1,
        }
    }
    match walls_and_gates((g,)).into_iter().flatten().max() {
        Some(INF) => -1,
        x => x.unwrap_or(0).max(0),
    }
}
fn courses(n: usize) -> (usize, Edges) {
    (n, (0..n - 1).map(|i| [i + 1, i]).collect())
}
fn can_finish(input: (usize, Edges)) -> bool {
    input.0 == find_order(input).len()
}
fn find_order((n, edges): (usize, Edges)) -> Vec<usize> {
    let mut next = vec![vec![]; n];
    let mut degree = vec![0; n];
    for [a, b] in edges {
        next[b].push(a);
        degree[a] += 1
    }
    let mut ready: BinaryHeap<_> = (0..n).filter(|&i| degree[i] == 0).map(Reverse).collect();
    let mut order = vec![];
    while let Some(Reverse(i)) = ready.pop() {
        order.push(i);
        for &j in &next[i] {
            degree[j] -= 1;
            if degree[j] == 0 {
                ready.push(Reverse(j))
            }
        }
    }
    if order.len() == n {
        order
    } else {
        vec![]
    }
}
fn alien_order((words,): (Vec<String>,)) -> String {
    let letters: Vec<_> = words
        .iter()
        .flat_map(|w| w.chars())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut edges = vec![];
    for pair in words.windows(2) {
        if let Some((a, b)) = pair[0].chars().zip(pair[1].chars()).find(|(a, b)| a != b) {
            edges.push([
                letters.binary_search(&b).unwrap(),
                letters.binary_search(&a).unwrap(),
            ])
        } else if pair[0].len() > pair[1].len() {
            return String::new();
        }
    }
    find_order((letters.len(), edges))
        .into_iter()
        .map(|i| letters[i])
        .collect()
}
fn join(parent: &mut [usize], [a, b]: [usize; 2]) -> bool {
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i]
        }
        i
    }
    let x = root(parent, a);
    let y = root(parent, b);
    parent[x] = y;
    x != y
}
fn find_redundant_connection((edges,): (Edges,)) -> Option<[usize; 2]> {
    let mut parent: Vec<_> = (0..=edges.len()).collect();
    edges.into_iter().find(|&e| !join(&mut parent, e))
}
fn count_components((n, edges): (usize, Edges)) -> usize {
    let mut parent: Vec<_> = (0..n).collect();
    n - edges.into_iter().filter(|&e| join(&mut parent, e)).count()
}
fn valid_tree((n, edges): (usize, Edges)) -> bool {
    edges.len() + 1 == n && count_components((n, edges)) == 1
}
fn dictionary(n: usize) -> (String, String, Vec<String>) {
    let words: Vec<String> = (0..n)
        .map(|i| {
            (0..5)
                .rev()
                .map(|j| char::from(b'a' + ((i / 10usize.pow(j)) % 10) as u8))
                .collect()
        })
        .collect();
    (words[0].clone(), words[n - 1].clone(), words)
}
fn ladder_length((begin, end, words): (String, String, Vec<String>)) -> usize {
    let mut unused: HashSet<_> = words.into_iter().map(String::into_bytes).collect();
    let mut q = VecDeque::from([(begin.into_bytes(), 1)]);
    while let Some((mut word, d)) = q.pop_front() {
        if word == end.as_bytes() {
            return d;
        }
        for i in 0..word.len() {
            let old = word[i];
            for c in b'a'..=b'z' {
                word[i] = c;
                if let Some(next) = unused.take(&word) {
                    q.push_back((next, d + 1))
                }
            }
            word[i] = old
        }
    }
    0
}
fn find_itinerary((tickets,): (Vec<[String; 2]>,)) -> Vec<String> {
    let mut dest = HashMap::new();
    for [from, to] in tickets {
        dest.entry(from)
            .or_insert_with(BinaryHeap::new)
            .push(Reverse(to))
    }
    let mut stack = vec![String::from("JFK")];
    let mut out = vec![];
    while let Some(a) = stack.last() {
        if let Some(Reverse(b)) = dest.get_mut(a).and_then(BinaryHeap::pop) {
            stack.push(b)
        } else {
            out.push(stack.pop().unwrap())
        }
    }
    out.reverse();
    out
}
fn min_cost_connect_points((a,): (Vec<[i64; 2]>,)) -> i64 {
    let mut cost = vec![i64::MAX; a.len()];
    cost[0] = 0;
    let mut sum = 0;
    for _ in 0..a.len() {
        let (i, &v) = cost
            .iter()
            .enumerate()
            .filter(|(_, v)| **v >= 0)
            .min_by_key(|(_, v)| **v)
            .unwrap();
        sum += v;
        cost[i] = -1;
        for (j, [x, y]) in a.iter().enumerate() {
            cost[j] = cost[j].min((a[i][0] - x).abs() + (a[i][1] - y).abs())
        }
    }
    sum
}
fn network_delay_time((times, n, k): (Vec<[usize; 3]>, usize, usize)) -> i64 {
    let mut next = vec![vec![]; n + 1];
    for [a, b, t] in times {
        next[a].push((b, t))
    }
    let mut d = vec![usize::MAX; n + 1];
    d[k] = 0;
    let mut q = BinaryHeap::from([Reverse((0, k))]);
    while let Some(Reverse((t, i))) = q.pop() {
        if d[i] != t {
            continue;
        }
        for &(j, w) in &next[i] {
            if t + w < d[j] {
                d[j] = t + w;
                q.push(Reverse((t + w, j)))
            }
        }
    }
    i64::try_from(*d[1..].iter().max().unwrap()).unwrap_or(-1)
}
fn swim_in_water((g,): (Grid,)) -> i64 {
    let n = g.len();
    let mut seen = vec![vec![false; n]; n];
    let mut q = BinaryHeap::from([Reverse((g[0][0], (0, 0)))]);
    while let Some(Reverse((t, p))) = q.pop() {
        if p == (n - 1, n - 1) {
            return t;
        }
        for (i, j) in neighbors(p, n, n) {
            if !seen[i][j] {
                seen[i][j] = true;
                q.push(Reverse((t.max(g[i][j]), (i, j))))
            }
        }
    }
    unreachable!()
}
fn find_cheapest_price(
    (n, flights, src, dst, k): (usize, Vec<[usize; 3]>, usize, usize, usize),
) -> i64 {
    let mut d = vec![usize::MAX; n];
    d[src] = 0;
    for _ in 0..=k {
        let old = d.clone();
        for &[a, b, c] in &flights {
            d[b] = d[b].min(old[a].saturating_add(c))
        }
    }
    i64::try_from(d[dst]).unwrap_or(-1)
}

pub(super) fn references() -> Vec<super::Reference> {
    vec![
        case!("number-of-islands", num_islands, |n| (square(n, |r, c| {
            if (r / 2 + c / 2) % 2 == 0 {
                '1'
            } else {
                '0'
            }
        }),)),
        case!("clone-graph", clone_graph),
        case!("max-area-of-island", max_area_of_island, |n| (square(
            n,
            |r, c| i64::from(r * c % 3 != 0)
        ),)),
        case!("pacific-atlantic", pacific_atlantic, |n| (square(
            n,
            |r, c| ((r + c) % 7) as i64
        ),)),
        case!("surrounded-regions", solve, |n| (square(n, |r, c| {
            if (r + c) % 3 == 0 {
                'X'
            } else {
                'O'
            }
        }),)),
        case!("rotting-oranges", oranges_rotting, |n| (square(
            n,
            |r, c| if r + c == 0 { 2 } else { 1 }
        ),)),
        case!("walls-and-gates", walls_and_gates, |n| (square(
            n,
            |r, c| if r + c == 0 { 0 } else { INF }
        ),)),
        case!("course-schedule", can_finish, |n| courses(n)),
        case!("course-order", find_order, |n| courses(n)),
        case!("redundant-connection", find_redundant_connection, |n| ((1
            ..n)
            .map(|i| [i, i + 1])
            .chain([[1, n]])
            .collect(),)),
        case!("connected-components", count_components, |n| (
            n,
            (0..n - 1).step_by(2).map(|i| [i, i + 1]).collect()
        )),
        case!("graph-valid-tree", valid_tree, |n| (
            n,
            (0..n - 1).map(|i| [i, i + 1]).collect()
        )),
        case!("word-ladder", ladder_length, |n| dictionary(n)),
        case!("reconstruct-itinerary", find_itinerary, |n| (
            std::iter::once(["JFK".into(), "A".into()])
                .chain((0..n).flat_map(|_| [["A".into(), "B".into()], ["B".into(), "A".into()]]))
                .collect(),
        )),
        case!("min-cost-connect-points", min_cost_connect_points, |n| ((0
            ..n as i64)
            .map(|i| [i * 7 % 1000, i * 13 % 997])
            .collect(),)),
        case!("network-delay-time", network_delay_time, |n| (
            (1..n)
                .map(|i| [i, i + 1, 1])
                .chain((2..=n).map(|i| [1, i, n]))
                .collect(),
            n,
            1
        )),
        case!("swim-in-rising-water", swim_in_water),
        case!("alien-dictionary", alien_order),
        case!("cheapest-flights-k-stops", find_cheapest_price),
    ]
}
