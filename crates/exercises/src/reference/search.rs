//! Trie search and backtracking.
use std::collections::{BTreeSet, HashMap};
type Board = Vec<Vec<char>>;
fn word_puzzle(n: usize) -> (Board, Vec<String>) {
    // Python Random(7).choice uses the top three bits and rejects 5..7.
    let mut rng = rand_mt::Mt::new_with_key([7]);
    let mut letter = || loop {
        let x = rng.next_u32() >> 29;
        if x < 5 {
            break char::from(b'a' + x as u8);
        }
    };
    let side = n.isqrt();
    let board = (0..side)
        .map(|_| (0..side).map(|_| letter()).collect())
        .collect();
    let words = (0..200)
        .map(|_| (0..6).map(|_| letter()).chain(['z']).collect())
        .collect();
    (board, words)
}
#[derive(Default)]
struct Trie {
    next: HashMap<char, Trie>,
    word: Option<String>,
}
impl Trie {
    fn visit(&self, b: &mut Board, r: usize, c: usize, out: &mut BTreeSet<String>) {
        let Some(&ch) = b.get(r).and_then(|row| row.get(c)) else {
            return;
        };
        let Some(child) = self.next.get(&ch) else {
            return;
        };
        if let Some(w) = &child.word {
            out.insert(w.clone());
        }
        b[r][c] = '\0';
        for (i, j) in [
            (r.wrapping_sub(1), c),
            (r + 1, c),
            (r, c.wrapping_sub(1)),
            (r, c + 1),
        ] {
            child.visit(b, i, j, out)
        }
        b[r][c] = ch;
    }
}
fn find_words((mut board, words): (Board, Vec<String>)) -> BTreeSet<String> {
    let mut root = Trie::default();
    for word in words {
        let mut t = &mut root;
        for c in word.chars() {
            t = t.next.entry(c).or_default()
        }
        t.word = Some(word)
    }
    let mut out = BTreeSet::new();
    for r in 0..board.len() {
        for c in 0..board[r].len() {
            root.visit(&mut board, r, c, &mut out)
        }
    }
    out
}
fn exist((b, w): (Board, String)) -> bool {
    !find_words((b, vec![w])).is_empty()
}
fn subsets((a,): (Vec<i64>,)) -> Vec<Vec<i64>> {
    let mut out = vec![vec![]];
    for x in a {
        for i in 0..out.len() {
            let mut v = out[i].clone();
            v.push(x);
            out.push(v)
        }
    }
    out
}
fn subsets_with_dup((mut a,): (Vec<i64>,)) -> BTreeSet<Vec<i64>> {
    a.sort_unstable();
    subsets((a,)).into_iter().collect()
}
fn sums(mut a: Vec<i64>, target: i64, reuse: bool) -> Vec<Vec<i64>> {
    fn visit(a: &[i64], t: i64, reuse: bool, path: &mut Vec<i64>, out: &mut Vec<Vec<i64>>) {
        if t == 0 {
            out.push(path.clone());
            return;
        }
        for (i, &x) in a.iter().enumerate() {
            if x > t {
                break;
            }
            if i > 0 && x == a[i - 1] {
                continue;
            }
            path.push(x);
            visit(&a[i + usize::from(!reuse)..], t - x, reuse, path, out);
            path.pop();
        }
    }
    a.sort_unstable();
    let mut out = vec![];
    visit(&a, target, reuse, &mut vec![], &mut out);
    out
}
fn combination_sum((a, t): (Vec<i64>, i64)) -> Vec<Vec<i64>> {
    sums(a, t, true)
}
fn combination_sum2((a, t): (Vec<i64>, i64)) -> Vec<Vec<i64>> {
    sums(a, t, false)
}
fn permute((mut a,): (Vec<i64>,)) -> Vec<Vec<i64>> {
    fn visit(a: &mut [i64], i: usize, out: &mut Vec<Vec<i64>>) {
        if i == a.len() {
            out.push(a.to_vec())
        }
        for j in i..a.len() {
            a.swap(i, j);
            visit(a, i + 1, out);
            a.swap(i, j)
        }
    }
    let mut out = vec![];
    visit(&mut a, 0, &mut out);
    out
}
fn partition((s,): (String,)) -> Vec<Vec<String>> {
    fn visit(s: &str, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        if s.is_empty() {
            out.push(path.clone())
        }
        for (i, ch) in s.char_indices() {
            let (a, b) = s.split_at(i + ch.len_utf8());
            if a.chars().eq(a.chars().rev()) {
                path.push(a.into());
                visit(b, path, out);
                path.pop();
            }
        }
    }
    let mut out = vec![];
    visit(&s, &mut vec![], &mut out);
    out
}
fn letter_combinations((s,): (String,)) -> Vec<String> {
    if s.is_empty() {
        return vec![];
    }
    let keys = ["abc", "def", "ghi", "jkl", "mno", "pqrs", "tuv", "wxyz"];
    s.bytes().fold(vec![String::new()], |old, d| {
        old.into_iter()
            .flat_map(|prefix| {
                keys[(d - b'2') as usize]
                    .chars()
                    .map(move |c| format!("{prefix}{c}"))
            })
            .collect()
    })
}
fn solve_n_queens((n,): (usize,)) -> Vec<Vec<String>> {
    fn visit(n: usize, cols: &mut Vec<usize>, out: &mut Vec<Vec<String>>) {
        let r = cols.len();
        if r == n {
            out.push(
                cols.iter()
                    .map(|&c| format!("{}Q{}", ".".repeat(c), ".".repeat(n - c - 1)))
                    .collect(),
            );
            return;
        }
        for c in 0..n {
            if cols
                .iter()
                .enumerate()
                .all(|(i, &j)| j != c && j.abs_diff(c) != r - i)
            {
                cols.push(c);
                visit(n, cols, out);
                cols.pop();
            }
        }
    }
    let mut out = vec![];
    visit(n, &mut vec![], &mut out);
    out
}

pub(super) fn references() -> Vec<super::Reference> {
    vec![
        case!("word-search-ii", find_words, |n| word_puzzle(n)),
        case!("subsets", subsets),
        case!("combination-sum", combination_sum),
        case!("permutations", permute),
        case!("subsets-with-duplicates", subsets_with_dup),
        case!("combination-sum-once", combination_sum2),
        case!("word-search", exist),
        case!("palindrome-partitioning", partition),
        case!("phone-letter-combinations", letter_combinations),
        case!("n-queens", solve_n_queens),
    ]
}
