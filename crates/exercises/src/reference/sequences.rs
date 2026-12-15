//! Two pointers, sliding windows and stacks. Each timed call consumes
//! the same typed input as its functional check.

use super::{arg, int, ints, text, texts, timed, Reference, WrongClass};
use serde_json::json;
use std::collections::{HashMap, VecDeque};

pub(super) fn references() -> Vec<Reference> {
    vec![
        Reference {
            id: "valid-palindrome",
            function: "is_palindrome",
            check: |a| Ok(json!(is_palindrome(text(arg(a, 0)?)?))),
            time: Some(|n, k| {
                timed(
                    k,
                    || {
                        let half = "a,B ".repeat(n as usize / 8);
                        format!("{half}{}", half.chars().rev().collect::<String>())
                    },
                    is_palindrome,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "two-sum-ii-input-array-is-sorted",
            function: "two_sum_sorted",
            check: |a| Ok(json!(two_sum_sorted((ints(arg(a, 0)?)?, int(arg(a, 1)?)?)))),
            time: Some(|n, k| timed(k, || ((0..n).collect(), 1), two_sum_sorted)),
            wrong_class: None,
        },
        Reference {
            id: "3sum",
            function: "three_sum",
            check: |a| Ok(json!(three_sum(ints(arg(a, 0)?)?))),
            time: Some(|n, k| timed(k, || triples(n), three_sum)),
            wrong_class: Some(WrongClass {
                check: |a| Ok(json!(cubic(ints(arg(a, 0)?)?))),
                time: |n, k| timed(k, || triples(n), cubic),
            }),
        },
        Reference {
            id: "container-with-most-water",
            function: "max_area",
            check: |a| Ok(json!(max_area(ints(arg(a, 0)?)?))),
            time: Some(|n, k| timed(k, || heights(n, 1000), max_area)),
            wrong_class: None,
        },
        Reference {
            id: "trapping-rain-water",
            function: "trap",
            check: |a| Ok(json!(trap(ints(arg(a, 0)?)?))),
            time: Some(|n, k| timed(k, || heights(n, 100), trap)),
            wrong_class: None,
        },
        Reference {
            id: "best-time-to-buy-and-sell-stock",
            function: "max_profit",
            check: |a| Ok(json!(max_profit(ints(arg(a, 0)?)?))),
            time: Some(|n, k| timed(k, || heights(n, 1000), max_profit)),
            wrong_class: None,
        },
        Reference {
            id: "longest-substring-without-repeating-characters",
            function: "length_of_longest_substring",
            check: |a| Ok(json!(unique_window(text(arg(a, 0)?)?))),
            time: Some(|n, k| {
                timed(
                    k,
                    || ('a'..='z').cycle().take(n as usize).collect(),
                    unique_window,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "longest-repeating-character-replacement",
            function: "character_replacement",
            check: |a| {
                Ok(json!(replacement((
                    text(arg(a, 0)?)?,
                    int(arg(a, 1)?)? as usize
                ))))
            },
            time: Some(|n, k| {
                timed(
                    k,
                    || {
                        (
                            (0..n)
                                .map(|i| ['A', 'B', 'C'][(i * i % 3) as usize])
                                .collect(),
                            5,
                        )
                    },
                    replacement,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "permutation-in-string",
            function: "check_inclusion",
            check: |a| Ok(json!(includes((text(arg(a, 0)?)?, text(arg(a, 1)?)?)))),
            time: Some(|n, k| timed(k, || ("zyx".into(), "ab".repeat(n as usize / 2)), includes)),
            wrong_class: None,
        },
        Reference {
            id: "minimum-window-substring",
            function: "min_window",
            check: |a| Ok(json!(min_window((text(arg(a, 0)?)?, text(arg(a, 1)?)?)))),
            time: Some(|n, k| {
                timed(
                    k,
                    || ("ab".repeat(n as usize / 2) + "c", "abc".into()),
                    min_window,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "sliding-window-maximum",
            function: "max_sliding_window",
            check: |a| {
                Ok(json!(max_window((
                    ints(arg(a, 0)?)?,
                    int(arg(a, 1)?)? as usize
                ))))
            },
            time: Some(|n, k| timed(k, || ((1..=n).rev().collect(), n as usize / 10), max_window)),
            wrong_class: None,
        },
        Reference {
            id: "valid-parentheses",
            function: "is_valid",
            check: |a| Ok(json!(valid(text(arg(a, 0)?)?))),
            time: Some(|n, k| {
                timed(
                    k,
                    || "([{".repeat(n as usize / 3) + &"}])".repeat(n as usize / 3),
                    valid,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "evaluate-reverse-polish-notation",
            function: "eval_rpn",
            check: |a| {
                Ok(json!(
                    eval_rpn(texts(arg(a, 0)?)?).ok_or("invalid expression")?
                ))
            },
            time: Some(|n, k| {
                timed(
                    k,
                    || {
                        std::iter::once("1")
                            .chain(["1", "+"].into_iter().cycle().take(2 * n as usize))
                            .map(str::to_owned)
                            .collect()
                    },
                    eval_rpn,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "generate-parentheses",
            function: "generate_parenthesis",
            check: |a| Ok(json!(parentheses(int(arg(a, 0)?)?))),
            time: None,
            wrong_class: None,
        },
        Reference {
            id: "daily-temperatures",
            function: "daily_temperatures",
            check: |a| Ok(json!(temperatures(ints(arg(a, 0)?)?))),
            time: Some(|n, k| timed(k, || (1..=n).rev().chain([n + 1]).collect(), temperatures)),
            wrong_class: None,
        },
        Reference {
            id: "car-fleet",
            function: "car_fleet",
            check: |a| {
                Ok(json!(fleets((
                    int(arg(a, 0)?)?,
                    ints(arg(a, 1)?)?,
                    ints(arg(a, 2)?)?
                ))))
            },
            time: Some(|n, k| {
                timed(
                    k,
                    || {
                        (
                            10 * n + 1,
                            (0..n).collect(),
                            (0..n).map(|i| 1 + i % 7).collect(),
                        )
                    },
                    fleets,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "largest-rectangle-in-histogram",
            function: "largest_rectangle_area",
            check: |a| Ok(json!(rectangle(ints(arg(a, 0)?)?))),
            time: Some(|n, k| timed(k, || (0..n).collect(), rectangle)),
            wrong_class: None,
        },
    ]
}

fn heights(n: i64, modulus: i64) -> Vec<i64> {
    (0..n).map(|i| (i * 7919) % modulus).collect()
}

fn is_palindrome(s: String) -> bool {
    let letters = s
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase);
    letters.clone().eq(letters.rev())
}

fn two_sum_sorted((nums, target): (Vec<i64>, i64)) -> Option<[usize; 2]> {
    let (mut l, mut r) = (0, nums.len().checked_sub(1)?);
    while l < r {
        match (nums[l] + nums[r]).cmp(&target) {
            std::cmp::Ordering::Equal => return Some([l + 1, r + 1]),
            std::cmp::Ordering::Less => l += 1,
            std::cmp::Ordering::Greater => r -= 1,
        }
    }
    None
}

fn triples(n: i64) -> Vec<i64> {
    ((-n).div_euclid(2)..n / 2).collect()
}

fn three_sum(mut nums: Vec<i64>) -> Vec<[i64; 3]> {
    nums.sort_unstable();
    let mut out = Vec::new();
    for (i, &x) in nums.iter().enumerate() {
        if i > 0 && nums[i - 1] == x {
            continue;
        }
        let (mut l, mut r) = (i + 1, nums.len() - 1);
        while l < r {
            let sum = x + nums[l] + nums[r];
            if sum == 0 {
                out.push([x, nums[l], nums[r]]);
                l += 1;
                r -= 1;
                while l < r && nums[l] == nums[l - 1] {
                    l += 1;
                }
            } else if sum < 0 {
                l += 1
            } else {
                r -= 1
            }
        }
    }
    out
}

/// Correct answers with a deliberate third loop for the growth control.
fn cubic(mut nums: Vec<i64>) -> Vec<[i64; 3]> {
    nums.sort_unstable();
    let mut out = Vec::new();
    for (i, &x) in nums.iter().enumerate() {
        if i > 0 && nums[i - 1] == x {
            continue;
        }
        for j in i + 1..nums.len() {
            if j > i + 1 && nums[j - 1] == nums[j] {
                continue;
            }
            for &z in &nums[j + 1..] {
                if x + nums[j] + z == 0 {
                    out.push([x, nums[j], z]);
                    break;
                }
            }
        }
    }
    out
}

fn max_area(h: Vec<i64>) -> i64 {
    let (mut l, mut r, mut best) = (0, h.len().saturating_sub(1), 0);
    while l < r {
        best = best.max((r - l) as i64 * h[l].min(h[r]));
        if h[l] < h[r] {
            l += 1
        } else {
            r -= 1
        }
    }
    best
}

fn trap(h: Vec<i64>) -> i64 {
    let (mut l, mut r, mut left, mut right, mut water) = (0, h.len(), 0, 0, 0);
    while l < r {
        if h[l] <= h[r - 1] {
            left = left.max(h[l]);
            water += left - h[l];
            l += 1;
        } else {
            r -= 1;
            right = right.max(h[r]);
            water += right - h[r];
        }
    }
    water
}

fn max_profit(prices: Vec<i64>) -> i64 {
    let (mut low, mut best) = (i64::MAX, 0);
    for price in prices {
        low = low.min(price);
        best = best.max(price - low);
    }
    best
}

fn unique_window(s: String) -> usize {
    let mut next = HashMap::new();
    let (mut left, mut best) = (0, 0);
    for (i, c) in s.chars().enumerate() {
        left = left.max(next.insert(c, i + 1).unwrap_or(0));
        best = best.max(i + 1 - left);
    }
    best
}

fn replacement((s, k): (String, usize)) -> usize {
    let mut counts = HashMap::new();
    let mut start = s.chars();
    let (mut most, mut size) = (0, 0);
    for c in s.chars() {
        let count = counts.entry(c).or_insert(0);
        *count += 1;
        most = most.max(*count);
        if size < most + k {
            size += 1
        } else if let Some(first) = start.next() {
            *counts.entry(first).or_default() -= 1;
        }
    }
    size
}

fn includes((pattern, s): (String, String)) -> bool {
    let size = pattern.len();
    let mut delta = [0i32; 256];
    for b in pattern.bytes() {
        delta[b as usize] += 1
    }
    for (i, b) in s.bytes().enumerate() {
        delta[b as usize] -= 1;
        if i >= size {
            delta[s.as_bytes()[i - size] as usize] += 1;
        }
        if i + 1 >= size && delta == [0; 256] {
            return true;
        }
    }
    size == 0
}

fn min_window((s, t): (String, String)) -> String {
    let mut need = HashMap::new();
    for c in t.chars() {
        *need.entry(c).or_insert(0i64) += 1;
    }
    let mut missing = t.chars().count();
    if missing == 0 {
        return String::new();
    }
    let mut start = s.char_indices();
    let mut left = 0;
    let mut best = None;
    for (i, c) in s.char_indices() {
        let count = need.entry(c).or_default();
        if *count > 0 {
            missing -= 1
        }
        *count -= 1;
        let end = i + c.len_utf8();
        while missing == 0 {
            if best.is_none_or(|(l, r)| end - left < r - l) {
                best = Some((left, end));
            }
            let Some((j, first)) = start.next() else {
                break;
            };
            left = j + first.len_utf8();
            let count = need.entry(first).or_default();
            *count += 1;
            if *count > 0 {
                missing += 1;
            }
        }
    }
    best.map_or_else(String::new, |(l, r)| s[l..r].to_owned())
}

fn max_window((nums, k): (Vec<i64>, usize)) -> Vec<i64> {
    let mut queue = VecDeque::new();
    let mut out = Vec::new();
    for (i, &x) in nums.iter().enumerate() {
        if queue.front().is_some_and(|&j| j + k <= i) {
            queue.pop_front();
        }
        while queue.back().is_some_and(|&j| nums[j] <= x) {
            queue.pop_back();
        }
        queue.push_back(i);
        if i + 1 >= k {
            out.push(nums[queue[0]]);
        }
    }
    out
}

fn valid(s: String) -> bool {
    let mut stack = Vec::new();
    for c in s.chars() {
        match c {
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            '{' => stack.push('}'),
            _ if stack.pop() != Some(c) => return false,
            _ => {}
        }
    }
    stack.is_empty()
}

fn eval_rpn(tokens: Vec<String>) -> Option<i64> {
    let mut stack: Vec<i64> = Vec::new();
    for token in tokens {
        if let Ok(n) = token.parse() {
            stack.push(n);
            continue;
        }
        let b = stack.pop()?;
        let a = stack.pop()?;
        stack.push(match token.as_str() {
            "+" => a.checked_add(b)?,
            "-" => a.checked_sub(b)?,
            "*" => a.checked_mul(b)?,
            "/" => a.checked_div(b)?,
            _ => return None,
        });
    }
    stack.pop().filter(|_| stack.is_empty())
}

fn parentheses(n: i64) -> Vec<String> {
    fn visit(s: &mut String, open: i64, close: i64, out: &mut Vec<String>) {
        if close == 0 {
            out.push(s.clone());
            return;
        }
        if open > 0 {
            s.push('(');
            visit(s, open - 1, close, out);
            s.pop();
        }
        if close > open {
            s.push(')');
            visit(s, open, close - 1, out);
            s.pop();
        }
    }
    let mut out = Vec::new();
    visit(&mut String::new(), n, n, &mut out);
    out
}

fn temperatures(days: Vec<i64>) -> Vec<usize> {
    let mut stack = Vec::new();
    let mut out = vec![0; days.len()];
    for (i, &today) in days.iter().enumerate() {
        while stack.last().is_some_and(|&j| days[j] < today) {
            let j = stack.pop().unwrap();
            out[j] = i - j;
        }
        stack.push(i);
    }
    out
}

fn fleets((target, positions, speeds): (i64, Vec<i64>, Vec<i64>)) -> usize {
    let mut cars: Vec<_> = positions.into_iter().zip(speeds).collect();
    cars.sort_unstable();
    let (mut count, mut last) = (0, 0.0);
    for (pos, speed) in cars.into_iter().rev() {
        let time = (target - pos) as f64 / speed as f64;
        if time > last {
            count += 1;
            last = time;
        }
    }
    count
}

fn rectangle(heights: Vec<i64>) -> i64 {
    let mut stack = Vec::new();
    let mut best = 0;
    for (i, h) in heights.into_iter().chain([0]).enumerate() {
        let mut start = i;
        while stack.last().is_some_and(|&(_, prev)| prev > h) {
            let (j, prev) = stack.pop().unwrap();
            best = best.max((i - j) as i64 * prev);
            start = j;
        }
        stack.push((start, h));
    }
    best
}
