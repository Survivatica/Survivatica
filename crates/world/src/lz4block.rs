//! The LZ4 stream Minecraft writes (compression 4, since 24w04a): the block
//! format of lz4-java's `LZ4BlockOutputStream`, not the standard LZ4 frame.
//!
//! A sequence of blocks, each with a 21-byte header:
//! `"LZ4Block"`, a token (method in the high nibble: 0x10 raw, 0x20 LZ4),
//! compressed length, original length and an xxHash32 checksum (little
//! endian). The stream ends with an empty block.

use crate::{Error, Result};

const MAGIC: &[u8; 8] = b"LZ4Block";
const HEADER: usize = 21;
const METHOD_RAW: u8 = 0x10;
const METHOD_LZ4: u8 = 0x20;
/// Upper bound on the decoded size of one chunk.
const MAX_OUTPUT: usize = 64 << 20;
/// lz4-java limits blocks to 32 MiB.
const MAX_BLOCK: usize = 32 << 20;

fn le32(b: &[u8]) -> usize {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize
}

pub fn decode(mut input: &[u8]) -> Result<Vec<u8>> {
    let torn = |what: &str| Error::Torn(format!("LZ4 stream: {what}"));
    let mut out = Vec::new();
    loop {
        if input.is_empty() {
            // Some writers omit the final empty block.
            return Ok(out);
        }
        if input.len() < HEADER || &input[..8] != MAGIC {
            return Err(torn("bad block header"));
        }
        let method = input[8] & 0xF0;
        let compressed = le32(&input[9..13]);
        let original = le32(&input[13..17]);
        input = &input[HEADER..];
        if original == 0 {
            return Ok(out);
        }
        if original > MAX_BLOCK || compressed > MAX_BLOCK || compressed > input.len() {
            return Err(torn("block too large"));
        }
        if out.len() + original > MAX_OUTPUT {
            return Err(Error::Format("chunk too large".into()));
        }
        let block = &input[..compressed];
        match method {
            METHOD_RAW if compressed == original => out.extend_from_slice(block),
            METHOD_LZ4 => {
                let start = out.len();
                out.resize(start + original, 0);
                let n = lz4_flex::block::decompress_into(block, &mut out[start..]).map_err(|e| torn(&e.to_string()))?;
                if n != original {
                    return Err(torn("wrong decoded size"));
                }
            }
            _ => return Err(torn("unknown method")),
        }
        input = &input[compressed..];
    }
}

#[cfg(test)]
pub(crate) fn encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in data.chunks(64 << 10) {
        let c = lz4_flex::block::compress(chunk);
        out.extend_from_slice(MAGIC);
        out.push(METHOD_LZ4 | 0x0A);
        out.extend_from_slice(&(c.len() as u32).to_le_bytes());
        out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&c);
    }
    out.extend_from_slice(MAGIC);
    out.push(METHOD_RAW);
    out.extend_from_slice(&[0; 12]);
    out
}
