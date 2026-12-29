//! Reads one file out of a ZIP, to show that a frozen file came out of the archive that the
//! publisher lists.

/// Whether the data starts as a ZIP does.
pub fn is_zip(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04")
}

fn number(data: &[u8], at: usize, bytes: usize) -> Option<usize> {
    let raw = data.get(at..at.checked_add(bytes)?)?;
    Some(raw.iter().rev().fold(0, |all, b| all << 8 | *b as usize))
}

/// A rebuilt archive uses ZIP64 sizes on every entry but a classic directory.
/// Walk both tables in order: looking entries up by name loses repeated illustrations.
pub fn rebuilt(data: &[u8], members: &[String], name: &str, xml: &[u8]) -> Option<()> {
    use flate2::{Decompress, FlushDecompress, Status};
    use std::collections::HashMap;

    let end = data.len().checked_sub(22)?;
    let footer = &data[end..];
    let count = members.len() + 1;
    let mut directory = number(footer, 16, 4)?;
    if !footer.starts_with(b"PK\x05\x06\0\0\0\0")
        || number(footer, 8, 2)? != count
        || number(footer, 10, 2)? != count
        || number(footer, 20, 2)? != 0
        || end.checked_sub(directory)? != number(footer, 12, 4)?
        || !name.ends_with(".xml")
    {
        return None;
    }
    let files = data.get(..directory)?;
    let mut offset = 0;
    let mut remaining = 64 * 1024 * 1024usize;
    let mut seen = HashMap::new();
    for (i, expected) in members.iter().map(String::as_str).chain([name]).enumerate() {
        let last = i == members.len();
        if expected.is_empty()
            || !expected.bytes().all(|b| b.is_ascii_graphic())
            || expected.contains(['/', '\\', ':'])
            || matches!(expected, "." | "..")
            || !last && expected.to_ascii_lowercase().ends_with(".xml")
        {
            return None;
        }
        let local = files.get(offset..)?.get(..30)?;
        let central = data.get(directory..end)?.get(..46)?;
        if !local.starts_with(b"PK\x03\x04\x2d\0\0\0\x08\0")
            || local[18..26] != [255; 8]
            || number(local, 26, 2)? != expected.len()
            || number(local, 28, 2)? != 20
            || !central.starts_with(b"PK\x01\x02\x33\0")
            || central[6..32] != local[4..30]
            || central[32..42] != [0; 10]
            || number(central, 42, 4)? != offset
        {
            return None;
        }
        let width = expected.len() + 20;
        let fields = files.get(offset + 30..)?.get(..width)?;
        let extra = fields.strip_prefix(expected.as_bytes())?;
        if !extra.starts_with(b"\x01\0\x10\0")
            || data.get(directory + 46..end)?.get(..width)? != fields
        {
            return None;
        }
        let size = usize::try_from(u64::from_le_bytes(extra[4..12].try_into().ok()?)).ok()?;
        let packed = usize::try_from(u64::from_le_bytes(extra[12..20].try_into().ok()?)).ok()?;
        remaining = remaining.checked_sub(size)?;
        if size == 0 || last && size != xml.len() {
            return None;
        }
        let start = offset + 30 + width;
        let stream = files.get(start..)?.get(..packed)?;
        if seen
            .insert(expected, stream)
            .is_some_and(|previous| previous != stream)
        {
            return None;
        }
        let mut bytes = vec![0; size + 1];
        let mut decoder = Decompress::new(false);
        if decoder
            .decompress(stream, &mut bytes, FlushDecompress::Finish)
            .ok()?
            != Status::StreamEnd
            || decoder.total_in() != packed as u64
            || decoder.total_out() != size as u64
            || crc32fast::hash(&bytes[..size]) as usize != number(local, 14, 4)?
            || last && &bytes[..size] != xml
        {
            return None;
        }
        directory += 46 + width;
        offset = start + packed;
    }
    (offset == files.len() && directory == end).then_some(())
}

/// Whether the archive holds exactly one file with this name, and with these bytes. `None` when the
/// archive is damaged, encrypted or packed in a way this can't read.
pub fn holds(archive: &[u8], name: &str, wanted: &[u8]) -> Option<bool> {
    // The directory is at the end, before a comment of at most 65,535 bytes.
    let last = archive.len().checked_sub(22)?;
    let ends = |at: &usize| {
        archive[*at..].starts_with(b"PK\x05\x06")
            && number(archive, at + 20, 2) == Some(archive.len() - at - 22)
    };
    let end = (last.saturating_sub(65_535)..=last).rev().find(ends)?;
    let (count, mut at) = (number(archive, end + 10, 2)?, number(archive, end + 16, 4)?);
    let mut found = None;
    for _ in 0..count {
        if !archive.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let length = number(archive, at + 28, 2)?;
        let own = archive.get(at + 46..at + 46 + length)?;
        if own == name.as_bytes() && found.replace(at).is_some() {
            return None;
        }
        at += 46 + length + number(archive, at + 30, 2)? + number(archive, at + 32, 2)?;
    }
    let Some(entry) = found else {
        return Some(false);
    };
    let (flags, method) = (
        number(archive, entry + 8, 2)?,
        number(archive, entry + 10, 2)?,
    );
    let (packed, size) = (
        number(archive, entry + 20, 4)?,
        number(archive, entry + 24, 4)?,
    );
    let local = number(archive, entry + 42, 4)?;
    if flags & 1 == 1 || !archive.get(local..)?.starts_with(b"PK\x03\x04") {
        return None;
    }
    let start = local + 30 + number(archive, local + 26, 2)? + number(archive, local + 28, 2)?;
    let data = archive.get(start..start.checked_add(packed)?)?;
    if size != wanted.len() {
        return Some(false);
    }
    match method {
        0 => Some(data == wanted),
        8 => inflated(data, size).map(|own| own == wanted),
        _ => None,
    }
}

/// The bits of packed data, the lowest of each byte first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Option<usize> {
        let mut value = 0;
        for place in 0..count {
            let byte = *self.data.get(self.at / 8)? as usize;
            value |= (byte >> (self.at % 8) & 1) << place;
            self.at += 1;
        }
        Some(value)
    }
}

/// A Huffman code: how many codes each length has, and what they stand for in order.
struct Code {
    counts: [usize; 16],
    symbols: Vec<usize>,
}

impl Code {
    fn new(lengths: &[usize]) -> Self {
        let mut counts = [0; 16];
        lengths.iter().for_each(|length| counts[*length] += 1);
        counts[0] = 0;
        let mut symbols: Vec<usize> = (0..lengths.len()).filter(|s| lengths[*s] > 0).collect();
        symbols.sort_by_key(|symbol| lengths[*symbol]);
        Code { counts, symbols }
    }

    fn next(&self, bits: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for count in &self.counts[1..] {
            code |= bits.take(1)?;
            if code < first + count {
                return self.symbols.get(index + code - first).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// The two codes that a block of the third kind starts with.
fn own_codes(bits: &mut Bits) -> Option<(Code, Code)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let (literals, distances) = (bits.take(5)? + 257, bits.take(5)? + 1);
    let mut lengths = [0; 19];
    for place in &ORDER[..bits.take(4)? + 4] {
        lengths[*place] = bits.take(3)?;
    }
    let code = Code::new(&lengths);
    let mut lengths: Vec<usize> = Vec::new();
    while lengths.len() < literals + distances {
        let (length, times) = match code.next(bits)? {
            16 => (*lengths.last()?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            length => (length, 1),
        };
        lengths.extend(std::iter::repeat_n(length, times));
    }
    let whole = lengths.len() == literals + distances;
    let (literals, distances) = lengths.split_at(literals);
    whole.then(|| (Code::new(literals), Code::new(distances)))
}

/// The data unpacked, `None` when it's damaged or isn't exactly `size` bytes.
fn inflated(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut bits = Bits { data, at: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = bits.take(1)? == 1;
        let (literals, distances) = match bits.take(2)? {
            0 => {
                let start = bits.at.div_ceil(8);
                let length = number(data, start, 2)?;
                if length ^ 0xffff != number(data, start + 2, 2)? {
                    return None;
                }
                out.extend(data.get(start + 4..start + 4 + length)?);
                bits.at = (start + 4 + length) * 8;
                if last {
                    return (out.len() == size).then_some(out);
                }
                continue;
            }
            1 => {
                let lengths = [vec![8; 144], vec![9; 112], vec![7; 24], vec![8; 8]].concat();
                (Code::new(&lengths), Code::new(&[5; 30]))
            }
            2 => own_codes(&mut bits)?,
            _ => return None,
        };
        loop {
            let symbol = literals.next(&mut bits)?;
            let length = match symbol {
                0..256 => {
                    out.push(symbol as u8);
                    1
                }
                256 => break,
                257..265 => symbol - 254,
                265..285 => {
                    let more = (symbol - 261) / 4;
                    ((4 + (symbol - 261) % 4) << more) + 3 + bits.take(more)?
                }
                285 => 258,
                _ => return None,
            };
            if symbol > 256 {
                let symbol = distances.next(&mut bits)?;
                let distance = match symbol {
                    0..4 => symbol + 1,
                    4..30 => {
                        let more = symbol / 2 - 1;
                        ((2 + symbol % 2) << more) + 1 + bits.take(more)?
                    }
                    _ => return None,
                };
                let from = out.len().checked_sub(distance)?;
                (from..from + length).for_each(|at| out.push(out[at]));
            }
            if out.len() > size {
                return None;
            }
        }
        if last {
            return (out.len() == size).then_some(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made by Python's zipfile, with codes of its own.
    const PACKED: &str = "\
        504b030414000000080000002100ff83134376000000e6010000070000006163742e786d6c85d14d0a80201080\
        d1abb86b57fea41598a7e802462e5c646179ff88c6208a66fff89c71f46aa32521cda38b7d410b33f8c9114a62\
        0a1b59d25eeaea14463f1c03c72ee7c337e3c06a2427c075ffb93abfaa909e04c8e57f50811358b0c98b2013b6\
        e014b67107b0457e90e58b308adee43e0a7f450f504b0102140314000000080000002100ff83134376000000e6\
        0100000700000000000000000000008001000000006163742e786d6c504b05060000000001000100350000009b\
        0000000000";

    #[test]
    fn a_packed_file_is_compared_byte_for_byte() {
        let bytes = (0..PACKED.len()).step_by(2);
        let bytes = bytes.map(|at| u8::from_str_radix(&PACKED[at..at + 2], 16).unwrap());
        let mut zip: Vec<u8> = bytes.collect();
        let law = |number: usize| {
            let way = if number % 2 == 1 { "in" } else { "out" };
            format!(
                "<para number='{number}'>Tide {} runs {way}.</para>",
                number * number
            )
        };
        let law: String = (0..12).map(law).collect();
        let other = law.replace("Tide 121", "Tide 122");
        assert_eq!(holds(&zip, "act.xml", law.as_bytes()), Some(true));
        assert_eq!(holds(&zip, "act.xml", other.as_bytes()), Some(false));
        assert_eq!(holds(&zip, "annex.xml", law.as_bytes()), Some(false));
        assert_eq!(
            holds(&zip[..zip.len() - 1], "act.xml", law.as_bytes()),
            None
        );
        zip[60] ^= 4;
        assert_ne!(holds(&zip, "act.xml", law.as_bytes()), Some(true));
    }
}
