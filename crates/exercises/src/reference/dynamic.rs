//! One- and two-dimensional dynamic programming. The larger scale inputs
//! need arbitrary precision even when all functional answers fit in u64.
use num_bigint::BigUint;
use serde_json::Number;
use std::collections::HashMap;
fn number(x: BigUint) -> Number {
    x.to_string().parse().unwrap()
}

// Only the answer goes to the functional checker. The step count belongs
// to this invocation of the solver and is read by the scale check.
#[derive(serde::Serialize)]
#[serde(transparent)]
pub(super) struct Stairs {
    answer: Number,
    #[serde(skip)]
    pub(super) steps: usize,
}

// Count transitions in the actual solution. The cost of adding and
// printing growing BigUints is outside the exercise's unit-cost model.
pub(super) fn climb_stairs((n,): (usize,)) -> Stairs {
    let (mut a, mut b) = (BigUint::from(1u8), BigUint::from(1u8));
    let mut steps = 0;
    for _ in 1..n {
        a += &b;
        steps += 1;
        std::mem::swap(&mut a, &mut b)
    }
    Stairs {
        answer: number(b),
        steps,
    }
}

#[test]
fn recomputing_each_stair_prefix_fails_linear_growth() {
    use serde_json::json;
    let mut rows = Vec::new();
    for n in [64, 256, 1024] {
        let mut steps = 0;
        let mut answer = Number::from(0);
        for prefix in 1..=n {
            let result = climb_stairs((prefix,));
            answer = result.answer;
            steps += result.steps;
        }
        assert_eq!(answer, climb_stairs((n,)).answer);
        assert_eq!(steps, n * (n - 1) / 2);
        rows.push(json!({"n": n, "steps": steps}));
    }
    let cx = crate::decide::complexity(Some(&json!({"expected":"O(n)"})), &rows).unwrap();
    assert_eq!(cx["ok"], false);
    assert!(cx["slope"].as_f64().unwrap() >= 2.0);
}
fn min_cost_climbing_stairs((cost,): (Vec<i64>,)) -> i64 {
    let (mut a, mut b) = (0i64, 0);
    for x in cost {
        (a, b) = (b, x + a.min(b))
    }
    a.min(b)
}
fn houses(nums: &[i64]) -> i64 {
    let (mut a, mut b) = (0, 0i64);
    for x in nums {
        (a, b) = (b, b.max(a + x))
    }
    b
}
fn rob((a,): (Vec<i64>,)) -> i64 {
    houses(&a)
}
fn rob_circle((a,): (Vec<i64>,)) -> i64 {
    if a.len() < 2 {
        return houses(&a);
    }
    houses(&a[1..]).max(houses(&a[..a.len() - 1]))
}
fn palindromes(s: &str) -> (usize, String) {
    let a: Vec<_> = s.chars().collect();
    let (mut count, mut start, mut len) = (0, 0, 0);
    for i in 0..a.len() {
        for mut r in [i, i + 1] {
            let mut l = i;
            while r < a.len() && a.get(l) == Some(&a[r]) {
                count += 1;
                if r + 1 - l > len {
                    len = r + 1 - l;
                    start = l
                }
                if l == 0 {
                    break;
                }
                l -= 1;
                r += 1
            }
        }
    }
    (count, a[start..start + len].iter().collect())
}
fn longest_palindrome((s,): (String,)) -> String {
    palindromes(&s).1
}
fn count_substrings((s,): (String,)) -> usize {
    palindromes(&s).0
}
fn num_decodings((s,): (String,)) -> Number {
    let (mut a, mut b) = (BigUint::default(), BigUint::from(1u8));
    let mut last = 0;
    for c in s.bytes() {
        if !(last == b'1' || (last == b'2' && c <= b'6')) {
            a = BigUint::default()
        }
        if c != b'0' {
            a += &b
        }
        std::mem::swap(&mut a, &mut b);
        last = c
    }
    number(b)
}
fn coin_change((coins, n): (Vec<usize>, usize)) -> i64 {
    let mut d = vec![n + 1; n + 1];
    d[0] = 0;
    for c in coins {
        for i in c..=n {
            d[i] = d[i].min(d[i - c] + 1)
        }
    }
    if d[n] > n {
        -1
    } else {
        d[n] as i64
    }
}
fn max_product((a,): (Vec<i64>,)) -> i64 {
    let (mut lo, mut hi, mut best) = (1, 1, i64::MIN);
    for x in a {
        (lo, hi) = (x.min(x * lo).min(x * hi), x.max(x * lo).max(x * hi));
        best = best.max(hi)
    }
    best
}
fn word_break((s, words): (String, Vec<String>)) -> bool {
    let mut d = vec![false; s.len() + 1];
    d[0] = true;
    for i in 1..=s.len() {
        d[i] = words
            .iter()
            .any(|w| s.as_bytes()[..i].ends_with(w.as_bytes()) && d[i - w.len()])
    }
    d[s.len()]
}
fn length_of_lis((a,): (Vec<usize>,)) -> usize {
    let mut tails = vec![];
    for v in a {
        let i = tails.partition_point(|&x| x < v);
        if i == tails.len() {
            tails.push(v)
        } else {
            tails[i] = v
        }
    }
    tails.len()
}
fn can_partition((a,): (Vec<usize>,)) -> bool {
    let total: usize = a.iter().sum();
    if total % 2 == 1 {
        return false;
    }
    let n = total / 2;
    let mut d = vec![false; n + 1];
    d[0] = true;
    for x in a {
        for i in (x..=n).rev() {
            d[i] |= d[i - x]
        }
    }
    d[n]
}
fn unique_paths((m, n): (usize, usize)) -> Number {
    let mut d = vec![BigUint::from(1u8); n];
    for _ in 1..m {
        for j in 1..n {
            let (l, r) = d.split_at_mut(j);
            r[0] += &l[j - 1]
        }
    }
    number(d.pop().unwrap())
}
fn align(a: String, b: String, edit: bool) -> usize {
    let b: Vec<_> = b.chars().collect();
    let mut d: Vec<_> = (0..=b.len()).map(|i| if edit { i } else { 0 }).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diag = d[0];
        if edit {
            d[0] = i + 1
        }
        for (j, &y) in b.iter().enumerate() {
            let up = d[j + 1];
            d[j + 1] = if x == y {
                diag + usize::from(!edit)
            } else if edit {
                1 + diag.min(up).min(d[j])
            } else {
                up.max(d[j])
            };
            diag = up
        }
    }
    d[b.len()]
}
fn longest_common_subsequence((a, b): (String, String)) -> usize {
    align(a, b, false)
}
fn min_distance((a, b): (String, String)) -> usize {
    align(a, b, true)
}
fn max_profit_cooldown((prices,): (Vec<i64>,)) -> i64 {
    let (mut free, mut hold, mut sold) = (0i64, i64::MIN, 0);
    for p in prices {
        (free, hold, sold) = (free.max(sold), hold.max(free - p), hold + p)
    }
    free.max(sold)
}
fn change((n, coins): (usize, Vec<usize>)) -> u64 {
    let mut d = vec![0; n + 1];
    d[0] = 1;
    for c in coins {
        for i in c..=n {
            d[i] += d[i - c]
        }
    }
    d[n]
}
fn find_target_sum_ways((a, t): (Vec<i64>, i64)) -> usize {
    let mut d = HashMap::from([(0, 1)]);
    for x in a {
        let mut next = HashMap::new();
        for (k, v) in d {
            for i in [k + x, k - x] {
                *next.entry(i).or_default() += v
            }
        }
        d = next
    }
    d.get(&t).copied().unwrap_or(0)
}
fn is_interleave((a, b, c): (String, String, String)) -> bool {
    if a.len() + b.len() != c.len() {
        return false;
    }
    let mut d = vec![false; b.len() + 1];
    d[0] = true;
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            if i + j > 0 {
                let x = c.as_bytes()[i + j - 1];
                d[j] = (i > 0 && d[j] && a.as_bytes()[i - 1] == x)
                    || (j > 0 && d[j - 1] && b.as_bytes()[j - 1] == x)
            }
        }
    }
    d[b.len()]
}
fn longest_increasing_path((g,): (Vec<Vec<i64>>,)) -> usize {
    fn visit(g: &[Vec<i64>], d: &mut [Vec<usize>], r: usize, c: usize) -> usize {
        if d[r][c] == 0 {
            d[r][c] = 1 + super::graphs::neighbors((r, c), g.len(), g[0].len())
                .filter(|&(i, j)| g[i][j] > g[r][c])
                .map(|(i, j)| visit(g, d, i, j))
                .max()
                .unwrap_or(0)
        }
        d[r][c]
    }
    let mut d = vec![vec![0; g[0].len()]; g.len()];
    let mut best = 0;
    for i in 0..g.len() {
        for j in 0..g[i].len() {
            best = best.max(visit(&g, &mut d, i, j))
        }
    }
    best
}
fn num_distinct((s, t): (String, String)) -> Number {
    let t: Vec<_> = t.chars().collect();
    let mut d = vec![BigUint::default(); t.len() + 1];
    d[0] = 1u8.into();
    for c in s.chars() {
        for (j, &v) in t.iter().enumerate().rev() {
            if c == v {
                let (l, r) = d.split_at_mut(j + 1);
                r[0] += &l[j]
            }
        }
    }
    number(d.pop().unwrap())
}
fn max_coins((mut a,): (Vec<i64>,)) -> i64 {
    a.insert(0, 1);
    a.push(1);
    let n = a.len();
    let mut d = vec![vec![0; n]; n];
    for width in 2..n {
        for i in 0..n - width {
            let j = i + width;
            d[i][j] = (i + 1..j)
                .map(|k| d[i][k] + d[k][j] + a[i] * a[k] * a[j])
                .max()
                .unwrap()
        }
    }
    d[0][n - 1]
}
fn is_match((s, p): (String, String)) -> bool {
    let s = s.as_bytes();
    let p = p.as_bytes();
    let mut d = vec![vec![false; p.len() + 1]; s.len() + 1];
    d[0][0] = true;
    for i in 0..=s.len() {
        for j in 1..=p.len() {
            let matches = |x| i > 0 && (x == b'.' || x == s[i - 1]);
            d[i][j] = if p[j - 1] == b'*' {
                d[i][j - 2] || (matches(p[j - 2]) && d[i - 1][j])
            } else {
                matches(p[j - 1]) && d[i - 1][j - 1]
            }
        }
    }
    d[s.len()][p.len()]
}

pub(super) fn references() -> Vec<super::Reference> {
    vec![
        case!("climbing-stairs", climb_stairs, |n| (n,)),
        case!("min-cost-climbing-stairs", min_cost_climbing_stairs, |n| (
            (0..n as i64).map(|i| i % 7).collect(),
        )),
        case!("house-robber", rob, |n| ((0..n as i64)
            .map(|i| i % 100)
            .collect(),)),
        case!("house-robber-ii", rob_circle, |n| ((0..n as i64)
            .map(|i| i % 100)
            .collect(),)),
        case!("longest-palindromic-substring", longest_palindrome, |n| (
            "ab".repeat(n / 2),
        )),
        case!("palindromic-substrings", count_substrings, |n| (
            "ab".repeat(n / 2),
        )),
        case!("decode-ways", num_decodings, |n| ("1".repeat(n),)),
        case!("coin-change", coin_change, |n| (vec![3, 7, 11], n)),
        case!("maximum-product-subarray", max_product, |n| ((0..n)
            .map(|i| if i % 2 == 0 { 1 } else { -1 })
            .collect(),)),
        case!("word-break", word_break, |n| (
            "a".repeat(n) + "b",
            vec!["a".into(), "aa".into(), "aaa".into()]
        )),
        case!("longest-increasing-subsequence", length_of_lis, |n| ((0
            ..n)
            .map(|i| i * 7919 % n)
            .collect(),)),
        case!("partition-equal-subset-sum", can_partition),
        case!("unique-paths", unique_paths, |n| (n, n)),
        case!(
            "longest-common-subsequence",
            longest_common_subsequence,
            |n| ("ab".repeat(n / 2), "ba".repeat(n / 2))
        ),
        case!("stock-cooldown", max_profit_cooldown, |n| ((0..n as i64)
            .map(|i| i * 37 % 101)
            .collect(),)),
        case!("coin-change-ii", change, |n| (n, vec![1, 2, 5])),
        case!("target-sum", find_target_sum_ways),
        case!("interleaving-string", is_interleave, |n| (
            "a".repeat(n),
            "a".repeat(n),
            "a".repeat(2 * n)
        )),
        case!(
            "longest-increasing-path-matrix",
            longest_increasing_path,
            |n| {
                let side = n.isqrt().max(1);
                ((0..side)
                    .map(|r| (0..side).map(|c| (r * side + c) as i64).collect())
                    .collect(),)
            }
        ),
        case!("distinct-subsequences", num_distinct, |n| (
            "ab".repeat(n / 2),
            "ab".repeat(n / 20)
        )),
        case!("edit-distance", min_distance, |n| (
            "ab".repeat(n / 2),
            "ba".repeat(n / 2)
        )),
        case!("burst-balloons", max_coins),
        case!("regex-matching", is_match),
    ]
}
