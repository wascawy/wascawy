// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! LZMA1 compressor for `.art` bodies (lc=3, lp=0, pb=2, the properties
//! Mischief's files use).
//!
//! This first version emits every byte as a literal: a valid LZMA stream
//! that any LZMA decoder (including Mischief's `LzmaUncompress`) accepts,
//! with adaptive literal coding but no match finding. Files come out
//! larger than Mischief's own; a match-finding encoder can replace this
//! without changing the format.
//!
//! Output block layout (as read by `decompress`): `u32` little-endian
//! decompressed length, then the raw LZMA stream.

/// Probabilities are 11-bit; 0x400 is "no preference".
const CENTER: u16 = 0x400;

struct RangeEncoder {
    low: u64,
    range: u32,
    cache: u8,
    cache_size: u64,
    out: Vec<u8>,
}

impl RangeEncoder {
    fn new(out: Vec<u8>) -> Self {
        RangeEncoder { low: 0, range: u32::MAX, cache: 0, cache_size: 1, out }
    }

    fn shift_low(&mut self) {
        if (self.low as u32) < 0xff00_0000 || (self.low >> 32) != 0 {
            let carry = (self.low >> 32) as u8;
            let mut byte = self.cache;
            loop {
                self.out.push(byte.wrapping_add(carry));
                byte = 0xff;
                self.cache_size -= 1;
                if self.cache_size == 0 {
                    break;
                }
            }
            self.cache = (self.low >> 24) as u8;
        }
        self.cache_size += 1;
        self.low = (self.low & 0x00ff_ffff) << 8;
    }

    fn bit(&mut self, prob: &mut u16, bit: u32) {
        let bound = (self.range >> 11) * *prob as u32;
        if bit == 0 {
            self.range = bound;
            *prob += (2048 - *prob) >> 5;
        } else {
            self.low += bound as u64;
            self.range -= bound;
            *prob -= *prob >> 5;
        }
        while self.range < 0x0100_0000 {
            self.range <<= 8;
            self.shift_low();
        }
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift_low();
        }
        self.out
    }
}

/// Compresses an `.art` document body into a block for the container.
pub fn compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    let mut rc = RangeEncoder::new(out);

    // With only literals the coder never leaves state 0, so one "is match"
    // context per position mod 4 is all that's used.
    let mut is_match = [CENTER; 4];
    // Literal contexts: top 3 bits of the previous byte (lc = 3).
    let mut literals = vec![[CENTER; 0x300]; 8];
    let mut prev = 0u8;

    for (pos, &byte) in data.iter().enumerate() {
        rc.bit(&mut is_match[pos & 3], 0);
        let probs = &mut literals[(prev >> 5) as usize];
        let mut symbol = 1usize;
        for i in (0..8).rev() {
            let b = (byte >> i) as u32 & 1;
            rc.bit(&mut probs[symbol], b);
            symbol = (symbol << 1) | b as usize;
        }
        prev = byte;
    }
    rc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decompress::decompress;

    #[test]
    fn round_trips_through_our_decoder() {
        for data in [
            Vec::new(),
            vec![0u8; 1000],
            (0..=255u8).cycle().take(5000).collect::<Vec<_>>(),
            b"stroke stroke stroke pen pen pen".repeat(50),
        ] {
            assert_eq!(decompress(&compress(&data)).unwrap(), data);
        }
    }

    #[test]
    fn stream_starts_with_the_zero_byte_lzma_requires() {
        let block = compress(b"hello");
        assert_eq!(block[4], 0);
    }
}
