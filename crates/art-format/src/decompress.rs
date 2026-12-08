// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Decompressor for the body of a Mischief `.art` file.
//!
//! Ported from `mischief_unpack` in m1el's `artparser.py` (MIT, see
//! NOTICE.md). It turned out to be a by-hand reconstruction of standard
//! LZMA1 with properties lc=3, lp=0, pb=2 (Mischief links the LZMA SDK), and
//! the tests check it against Python's `lzma` module. The names here follow
//! the reconstruction; LZMA terms: `is_copy` = isMatch, `copy_kind` =
//! isRep/isRepG0..G2, `kind1_is_long` = isRep0Long, `recent` = rep0..rep3.
//!
//! Compressed block layout:
//! - `u32` little-endian: decompressed length
//! - raw LZMA stream: 1 byte (always 0), then 4 big-endian bytes that seed
//!   the range decoder.

use crate::Error;

/// Probabilities are 11-bit thresholds; 0x400 is "no preference".
const CENTER: u16 = 0x400;

/// Don't trust the declared length for up-front allocation.
const MAX_PREALLOC: usize = 16 << 20;

/// The most a body of `compressed` bytes may decompress to. Real files
/// expand by under 10×; LZMA can repeat bytes almost for free, so without
/// a limit a few crafted bytes could claim (and fill) gigabytes.
fn max_output(compressed: usize) -> usize {
    compressed.saturating_mul(256).clamp(64 << 20, 1 << 30)
}

/// How many zero bytes the decoder may read past the end of the input.
/// The Python reference pads exactly this many.
const END_PADDING: usize = 4;

struct Decoder<'a> {
    scale: u32,
    value: u32,
    input: &'a [u8],
    pos: usize,
    overrun: bool,
}

impl<'a> Decoder<'a> {
    fn new(input: &'a [u8]) -> Result<Self, Error> {
        let seed: [u8; 4] =
            input.get(..4).and_then(|s| s.try_into().ok()).ok_or(Error::Decompress("compressed stream shorter than 4 bytes"))?;
        Ok(Decoder { scale: u32::MAX, value: u32::from_be_bytes(seed), input, pos: 4, overrun: false })
    }

    #[inline(always)]
    fn next_byte(&mut self) -> u32 {
        let byte = match self.input.get(self.pos) {
            Some(&b) => b,
            None => {
                if self.pos >= self.input.len() + END_PADDING {
                    self.overrun = true;
                }
                0
            }
        };
        self.pos += 1;
        byte as u32
    }

    /// The format renormalizes at most once per bit (an `if`, not a `while`).
    #[inline(always)]
    fn renormalize(&mut self) {
        if self.scale < 0x0100_0000 {
            self.scale <<= 8;
            self.value = (self.value << 8) | self.next_byte();
        }
    }

    /// Decodes one bit with an adaptive probability, then updates it.
    #[inline(always)]
    fn bit(&mut self, prob: &mut u16) -> u32 {
        self.renormalize();
        let split = (self.scale >> 11) * (*prob as u32);
        if self.value < split {
            self.scale = split;
            *prob = *prob - ((*prob + 0x1f) >> 5) + 0x40;
            0
        } else {
            self.value -= split;
            self.scale -= split;
            *prob -= *prob >> 5;
            1
        }
    }

    /// Decodes one bit with fixed 50/50 probability.
    fn raw_bit(&mut self) -> u32 {
        self.renormalize();
        self.scale >>= 1;
        if self.value < self.scale {
            0
        } else {
            self.value -= self.scale;
            1
        }
    }
}

/// Counts 1-bits until a 0-bit or `N` bits, one context per position.
struct Unary<const N: usize>([u16; N]);

impl<const N: usize> Unary<N> {
    fn new() -> Self {
        Unary([CENTER; N])
    }

    fn get(&mut self, d: &mut Decoder) -> usize {
        for (i, prob) in self.0.iter_mut().enumerate() {
            if d.bit(prob) == 0 {
                return i;
            }
        }
        N
    }
}

/// `bits`-bit number, most significant bit first; each bit's context
/// depends on the bits already read.
struct MsbTree {
    probs: Vec<u16>,
    bits: u32,
}

impl MsbTree {
    fn new(bits: u32) -> Self {
        MsbTree { probs: vec![CENTER; 1 << bits], bits }
    }

    fn get(&mut self, d: &mut Decoder) -> u32 {
        let mut value = 0;
        for layer in 0..self.bits {
            let bit = d.bit(&mut self.probs[((1 << layer) | value) as usize]);
            value = (value << 1) | bit;
        }
        value
    }
}

/// Like [`MsbTree`] but least significant bit first.
struct LsbTree {
    probs: Vec<u16>,
    bits: u32,
}

impl LsbTree {
    fn new(bits: u32) -> Self {
        LsbTree { probs: vec![CENTER; 1 << bits], bits }
    }

    fn get(&mut self, d: &mut Decoder) -> u32 {
        let mut value = 0;
        for layer in 0..self.bits {
            let bit = d.bit(&mut self.probs[((1 << layer) | value) as usize]);
            value |= bit << layer;
        }
        value
    }
}

/// Literal byte, optionally predicted by a "match byte" (the byte that would
/// have come next had the previous copy continued). Prediction applies until
/// the first bit that differs from it.
///
/// One table of three 256-entry context sets, laid out as in the LZMA SDK so
/// the hot loops index it directly: 0x000 no prediction (or after the first
/// differing bit), 0x100 predicted bit 0, 0x200 predicted bit 1.
struct Literal([u16; 0x300]);

impl Literal {
    fn new() -> Self {
        Literal([CENTER; 0x300])
    }

    #[inline]
    fn get(&mut self, d: &mut Decoder, match_byte: Option<u8>) -> u8 {
        let probs = &mut self.0;
        let mut symbol: usize = 1;
        if let Some(m) = match_byte {
            let mut m = m as usize;
            // `offs` is 0x100 while still matching, 0 after a mismatch.
            let mut offs = 0x100;
            while symbol < 0x100 {
                m <<= 1;
                let match_bit = m & offs;
                let bit = d.bit(&mut probs[offs + match_bit + symbol]) as usize;
                symbol = (symbol << 1) | bit;
                offs &= if bit != 0 { match_bit } else { !match_bit };
            }
        } else {
            while symbol < 0x100 {
                let bit = d.bit(&mut probs[symbol & 0xff]) as usize;
                symbol = (symbol << 1) | bit;
            }
        }
        symbol as u8
    }
}

/// Copy length minus 2: ranges 0..7 and 8..15 (with 4 subcontexts chosen by
/// output position mod 4), and 16..271 (one shared context set).
struct Length {
    range: Unary<2>,
    low: [MsbTree; 4],
    mid: [MsbTree; 4],
    high: MsbTree,
}

impl Length {
    fn new() -> Self {
        Length {
            range: Unary::new(),
            low: std::array::from_fn(|_| MsbTree::new(3)),
            mid: std::array::from_fn(|_| MsbTree::new(3)),
            high: MsbTree::new(8),
        }
    }

    fn get(&mut self, d: &mut Decoder, subcontext: usize) -> usize {
        match self.range.get(d) {
            0 => self.low[subcontext].get(d) as usize,
            1 => 8 + self.mid[subcontext].get(d) as usize,
            _ => 16 + self.high.get(d) as usize,
        }
    }
}

/// Copy distance. A 6-bit slot gives distances 0..3 directly, or the top two
/// bits plus how many lower bits follow. Up to 5 lower bits use adaptive
/// contexts; beyond that, all but the lowest 4 are raw bits.
struct Distance {
    slot: [MsbTree; 4],
    medium: Vec<[LsbTree; 2]>,
    long_low: LsbTree,
}

impl Distance {
    fn new() -> Self {
        Distance {
            slot: std::array::from_fn(|_| MsbTree::new(6)),
            medium: (1..=5).map(|n| [LsbTree::new(n), LsbTree::new(n)]).collect(),
            long_low: LsbTree::new(4),
        }
    }

    fn get(&mut self, d: &mut Decoder, length_code: usize) -> usize {
        let slot = self.slot[length_code.min(3)].get(d);
        if slot < 4 {
            return slot as usize;
        }
        let second_bit = slot & 1;
        let extra_bits = 1 + ((slot - 4) >> 1);
        let mut result = (2 | second_bit) << extra_bits;
        if extra_bits < 6 {
            result |= self.medium[extra_bits as usize - 1][second_bit as usize].get(d);
        } else {
            for bit in (4..extra_bits).rev() {
                result |= d.raw_bit() << bit;
            }
            result |= self.long_low.get(d);
        }
        result as usize
    }
}

struct State {
    is_copy: [u16; 4],
    copy_kind: Unary<4>,
    kind1_is_long: [u16; 4],
    after_literal: usize,
}

impl State {
    fn new(after_literal: usize) -> Self {
        State { is_copy: [CENTER; 4], copy_kind: Unary::new(), kind1_is_long: [CENTER; 4], after_literal }
    }
}

// The 12 coder states, wired as in the reference implementation.
const BASE: usize = 0;
const AFTER_NEW_1: usize = 1; // -> AFTER_NEW_2 after a literal
const AFTER_NEW_2: usize = 2; // -> BASE
const AFTER_REUSE_1: usize = 3; // -> AFTER_REUSE_2
const AFTER_REUSE_2: usize = 4; // -> BASE
const AFTER_SHORT_1: usize = 5; // -> AFTER_SHORT_2
const AFTER_SHORT_2: usize = 6; // -> BASE
const NEW_AFTER_LIT: usize = 7; // new distance, previous op was a literal
const NEW_AFTER_COPY: usize = 8; // new distance, previous op was a copy
const COPY_AFTER_COPY: usize = 9; // reused distance or short copy, after a copy
const REUSE_AFTER_LIT: usize = 10;
const SHORT_AFTER_LIT: usize = 11;

fn new_states() -> Vec<State> {
    let after_literal = [
        BASE,
        AFTER_NEW_2,
        BASE,
        AFTER_REUSE_2,
        BASE,
        AFTER_SHORT_2,
        BASE,
        AFTER_NEW_1,
        AFTER_NEW_1,
        AFTER_REUSE_1,
        AFTER_REUSE_1,
        AFTER_SHORT_1,
    ];
    after_literal.into_iter().map(State::new).collect()
}

/// Returns the byte `distance + 1` positions before the end, or 0 if that
/// is before the start (the reference implementation's behaviour).
fn earlier_byte(out: &[u8], distance: usize) -> u8 {
    if distance >= out.len() { 0 } else { out[out.len() - distance - 1] }
}

/// Decompresses the body of an `.art` file (the block that follows the
/// header's compressed-size field).
pub fn decompress(block: &[u8]) -> Result<Vec<u8>, Error> {
    let header: [u8; 4] =
        block.get(..4).and_then(|s| s.try_into().ok()).ok_or(Error::Decompress("compressed block shorter than its header"))?;
    let out_len = u32::from_le_bytes(header) as usize;
    if out_len > max_output(block.len()) {
        return Err(Error::Decompress("declared size is implausibly large for the file"));
    }
    let mut d = Decoder::new(block.get(5..).unwrap_or(&[]))?;

    let mut out = Vec::with_capacity(out_len.min(MAX_PREALLOC));
    let mut literals: Vec<Literal> = (0..8).map(|_| Literal::new()).collect();
    let mut new_length = Length::new();
    let mut reused_length = Length::new();
    let mut distance_model = Distance::new();
    let mut recent = [0usize; 4];
    let mut states = new_states();

    let mut state = BASE;
    let mut last_was_copy = false;
    let mut match_byte: Option<u8> = None;

    while out.len() < out_len {
        if d.overrun {
            return Err(Error::Decompress("compressed stream ended early"));
        }
        let pos_ctx = out.len() & 3;
        if d.bit(&mut states[state].is_copy[pos_ctx]) == 0 {
            let prev = earlier_byte(&out, 0);
            let byte = literals[(prev >> 5) as usize].get(&mut d, match_byte);
            out.push(byte);
            state = states[state].after_literal;
            match_byte = None;
            last_was_copy = false;
            continue;
        }

        let kind = states[state].copy_kind.get(&mut d);
        let (len, distance);
        if kind == 0 {
            let code = new_length.get(&mut d, pos_ctx);
            len = code + 2;
            distance = distance_model.get(&mut d, code);
            recent.copy_within(0..3, 1);
            recent[0] = distance;
            state = if last_was_copy { NEW_AFTER_COPY } else { NEW_AFTER_LIT };
        } else if kind == 1 && d.bit(&mut states[state].kind1_is_long[pos_ctx]) == 0 {
            len = 1;
            distance = recent[0];
            state = if last_was_copy { COPY_AFTER_COPY } else { SHORT_AFTER_LIT };
        } else {
            len = reused_length.get(&mut d, pos_ctx) + 2;
            let index = kind - 1;
            distance = recent[index];
            recent.copy_within(0..index, 1);
            recent[0] = distance;
            state = if last_was_copy { COPY_AFTER_COPY } else { REUSE_AFTER_LIT };
        }

        if out.len() + len > out_len {
            return Err(Error::Decompress("copy runs past the declared length"));
        }
        for _ in 0..len {
            let b = earlier_byte(&out, distance);
            out.push(b);
        }
        match_byte = Some(earlier_byte(&out, distance));
        last_was_copy = true;
    }
    Ok(out)
}
