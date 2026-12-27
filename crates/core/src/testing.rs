//! Repeatable pseudo-random input for tests.

pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((self.0 >> 33) % n.max(1) as u64) as usize
    }

    pub fn text(&mut self, len: usize) -> Vec<u8> {
        const PARTS: [&str; 10] = ["a", "b", " ", "\n", "\r\n", "\t", "é", "漢", "word", "x("];
        let mut out = vec![];
        while out.len() < len {
            out.extend_from_slice(PARTS[self.below(PARTS.len())].as_bytes());
        }
        out
    }
}
