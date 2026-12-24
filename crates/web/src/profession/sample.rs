//! Select the same repeatable sample as Python's Random.sample.

use sha2::{Digest, Sha512};
use std::collections::HashSet;

const SAMPLE: usize = 30;
const POOL_LIMIT: usize = 277;
const STATE: usize = 624;

struct Random {
    state: [u32; STATE],
    next: usize,
}

impl Random {
    fn new(seed: &str) -> Self {
        // CPython expands a string seed with SHA-512, then passes the
        // integer's least-significant 32-bit word first to MT19937.
        let mut bytes = seed.as_bytes().to_vec();
        bytes.extend_from_slice(&Sha512::digest(seed.as_bytes()));
        let key: Vec<_> = bytes
            .rchunks(4)
            .map(|chunk| {
                let mut word = [0; 4];
                word[4 - chunk.len()..].copy_from_slice(chunk);
                u32::from_be_bytes(word)
            })
            .collect();
        let mut state = [0u32; STATE];
        state[0] = 19_650_218;
        for i in 1..STATE {
            let previous = state[i - 1];
            state[i] = 1_812_433_253u32
                .wrapping_mul(previous ^ (previous >> 30))
                .wrapping_add(i as u32);
        }
        let mut i = 1;
        for j in 0..STATE.max(key.len()) {
            let previous = state[i - 1];
            state[i] = (state[i] ^ (previous ^ (previous >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(key[j % key.len()])
                .wrapping_add((j % key.len()) as u32);
            Self::advance_seed(&mut state, &mut i);
        }
        for _ in 0..STATE - 1 {
            let previous = state[i - 1];
            state[i] = (state[i] ^ (previous ^ (previous >> 30)).wrapping_mul(1_566_083_941))
                .wrapping_sub(i as u32);
            Self::advance_seed(&mut state, &mut i);
        }
        state[0] = 0x8000_0000;
        Self { state, next: STATE }
    }

    fn advance_seed(state: &mut [u32; STATE], i: &mut usize) {
        *i += 1;
        if *i == STATE {
            state[0] = state[STATE - 1];
            *i = 1;
        }
    }

    fn word(&mut self) -> u32 {
        if self.next == STATE {
            for i in 0..STATE {
                let bits =
                    (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % STATE] & 0x7fff_ffff);
                let low = if bits & 1 == 0 { 0 } else { 0x9908_b0df };
                self.state[i] = self.state[(i + 397) % STATE] ^ (bits >> 1) ^ low;
            }
            self.next = 0;
        }
        let mut word = self.state[self.next];
        self.next += 1;
        word ^= word >> 11;
        word ^= (word << 7) & 0x9d2c_5680;
        word ^= (word << 15) & 0xefc6_0000;
        word ^ (word >> 18)
    }

    fn below(&mut self, limit: usize) -> usize {
        let bits = usize::BITS - limit.leading_zeros();
        debug_assert!(bits <= 32);
        loop {
            let candidate = (self.word() >> (32 - bits)) as usize;
            if candidate < limit {
                return candidate;
            }
        }
    }
}

pub(super) fn select<T: Copy>(mut ordered: Vec<T>, seed: &str, rule: &str) -> Vec<T> {
    let size = ordered.len();
    if size <= SAMPLE {
        return ordered;
    }
    let mut random = Random::new(&format!("{seed}:{rule}"));
    if size <= POOL_LIMIT {
        (0..SAMPLE)
            .map(|_| {
                let index = random.below(ordered.len());
                ordered.swap_remove(index)
            })
            .collect()
    } else {
        let mut picked = HashSet::new();
        (0..SAMPLE)
            .map(|_| loop {
                let index = random.below(size);
                if picked.insert(index) {
                    break ordered[index];
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::select;

    // Recorded with random.Random('4eac173f:education').sample(range(size), 30).
    #[test]
    fn sample_order_matches_python() {
        assert_eq!(
            select((0..31).collect(), "4eac173f", "education"),
            [
                2, 10, 13, 17, 27, 0, 15, 4, 30, 8, 22, 5, 18, 7, 29, 14, 9, 24, 23, 25, 16, 6, 3,
                21, 1, 28, 26, 19, 20, 11
            ]
        );
        assert_eq!(
            select((0..278).collect(), "4eac173f", "education"),
            [
                40, 165, 209, 276, 7, 247, 71, 33, 141, 95, 124, 170, 229, 136, 26, 197, 121, 116,
                119, 100, 214, 84, 62, 58, 9, 104, 48, 210, 250, 23
            ]
        );
    }
}
