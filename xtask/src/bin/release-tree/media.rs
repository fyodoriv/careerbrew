//! S7 checks the declared payload size and rejects all unrecognised chunks.
use flate2::{Decompress, FlushDecompress, Status};

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn named(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".png") || lower.ends_with(".wav")
}

pub fn valid(data: &[u8]) -> bool {
    if let Some(chunks) = data.strip_prefix(PNG) {
        return png(chunks).is_some();
    }
    if !data.starts_with(b"RIFF")
        || data.get(8..12) != Some(b"WAVE")
        || u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize + 8 != data.len()
    {
        return false;
    }
    let mut chunks = &data[12..];
    while !chunks.is_empty() {
        if chunks.len() < 8 || !matches!(&chunks[..4], b"fmt " | b"fact" | b"data") {
            return false;
        }
        let size = u32::from_le_bytes(chunks[4..8].try_into().unwrap()) as usize;
        let Some(rest) = chunks.get(8 + size.next_multiple_of(2)..) else {
            return false;
        };
        chunks = rest;
    }
    true
}

// Keep only one output block. A short stream, a second stream and a
// truncated checksum must all fail, even if the pixel count matches.
fn one_stream(bytes: &[u8], expected: u64) -> bool {
    let mut decoder = Decompress::new(true);
    let mut block = [0; 65536];
    loop {
        let (start, written) = (decoder.total_in(), decoder.total_out());
        let Ok(status) =
            decoder.decompress(&bytes[start as usize..], &mut block, FlushDecompress::None)
        else {
            return false;
        };
        if status == Status::StreamEnd {
            return decoder.total_in() == bytes.len() as u64 && decoder.total_out() == expected;
        }
        if decoder.total_out() > expected
            || (decoder.total_in(), decoder.total_out()) == (start, written)
        {
            return false;
        }
    }
}

fn header(body: &[u8]) -> Option<(u8, u64)> {
    if body.len() != 13 {
        return None;
    }
    let width = u64::from(u32::from_be_bytes(body[..4].try_into().ok()?));
    let height = u64::from(u32::from_be_bytes(body[4..8].try_into().ok()?));
    let (depth, colour) = (body[8], body[9]);
    if width == 0 || height == 0 || !matches!(depth, 1 | 2 | 4 | 8 | 16) || body[10..12] != [0, 0] {
        return None;
    }
    let channels = match colour {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    let bits = u64::from(depth) * channels;
    let grids: &[(u64, u64, u64, u64)] = match body[12] {
        0 => &[(0, 0, 1, 1)],
        1 => &[
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ],
        _ => return None,
    };
    let mut expected = 0u64;
    for &(x, y, dx, dy) in grids {
        let cols = width.saturating_sub(x).div_ceil(dx);
        let rows = height.saturating_sub(y).div_ceil(dy);
        if cols > 0 {
            expected = expected.checked_add(rows.checked_mul(1 + (cols * bits).div_ceil(8))?)?;
        }
    }
    Some((colour, expected))
}

fn png(mut chunks: &[u8]) -> Option<()> {
    let mut head = None;
    let mut palette = None;
    let mut pixels = vec![];
    loop {
        let size = u32::from_be_bytes(chunks.get(..4)?.try_into().ok()?) as usize;
        let kind = chunks.get(4..8)?;
        let body = chunks.get(8..8 + size)?;
        let crc = u32::from_be_bytes(chunks.get(8 + size..12 + size)?.try_into().ok()?);
        if crc32fast::hash(&chunks[4..8 + size]) != crc || head.is_none() != (kind == b"IHDR") {
            return None;
        }
        chunks = &chunks[12 + size..];
        let colour = head.map(|(colour, _)| colour);
        match kind {
            b"IHDR" => head = Some(header(body)?),
            b"PLTE" if palette.is_none() && size.is_multiple_of(3) && (3..=768).contains(&size) => {
                palette = Some(size / 3)
            }
            b"gAMA" if size == 4 => {}
            b"cHRM" if size == 32 => {}
            b"sRGB" if size == 1 => {}
            b"pHYs" if size == 9 => {}
            b"tRNS"
                if match colour? {
                    0 => size == 2,
                    2 => size == 6,
                    3 => (1..=palette?).contains(&size),
                    _ => false,
                } => {}
            b"sBIT"
                if size
                    == match colour? {
                        0 => 1,
                        2 | 3 => 3,
                        4 => 2,
                        6 => 4,
                        _ => return None,
                    } => {}
            b"bKGD"
                if size
                    == match colour? {
                        0 | 4 => 2,
                        2 | 6 => 6,
                        3 => 1,
                        _ => return None,
                    } => {}
            b"IDAT" => pixels.extend_from_slice(body),
            b"IEND" if size == 0 && chunks.is_empty() => {
                return one_stream(&pixels, head?.1).then_some(())
            }
            _ => return None,
        }
    }
}
