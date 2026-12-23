//! Read the !pl# key range from immutable LevelDB tables and newer journal
//! records. Skip partial writes, unknown formats and corrupt blocks. See
//! github.com/google/leveldb/blob/main/doc/{table_format,log_format}.md.
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const MAX_BLOCK: usize = 4 << 20;
type Visit<'a> = dyn FnMut(u64, &[u8], &[u8]) + 'a;

pub(super) fn varint(input: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (&b, rest) = input.split_first()?;
        *input = rest;
        n |= u64::from(b & 127) << shift;
        if b < 128 {
            return Some(n);
        }
    }
    None
}

pub(super) fn bytes<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let size = usize::try_from(varint(input)?).ok()?;
    let (data, rest) = input.split_at_checked(size)?;
    *input = rest;
    Some(data)
}

fn valid_crc(crc: u32, stored: &[u8]) -> bool {
    crc.rotate_right(15).wrapping_add(0xa282ead8).to_le_bytes() == stored
}

fn batch(mut b: &[u8], visit: &mut Visit<'_>) -> Option<()> {
    let seq = u64::from_le_bytes(b.get(..8)?.try_into().ok()?);
    let count = u32::from_le_bytes(b.get(8..12)?.try_into().ok()?);
    b = &b[12..];
    for i in 0..count {
        let (&kind, rest) = b.split_first()?;
        b = rest;
        let key = bytes(&mut b)?;
        let val = match kind {
            0 => &[][..],
            1 => bytes(&mut b)?,
            _ => return None,
        };
        if key.starts_with(b"!pl#") {
            visit(seq.checked_add(i.into())?, key, val);
        }
    }
    Some(())
}

fn journal(log: &[u8], visit: &mut Visit<'_>) {
    let mut pending = None;
    for mut block in log.chunks(32768) {
        while block.len() >= 7 {
            let size = u16::from_le_bytes([block[4], block[5]]) as usize;
            let kind = block[6];
            let Some(data) = block.get(7..7 + size) else {
                return;
            };
            if kind == 0 {
                break;
            }
            if !valid_crc(crc32c::crc32c(&block[6..7 + size]), &block[..4]) {
                return;
            }
            block = &block[7 + size..];
            match kind {
                1 => {
                    pending = None;
                    batch(data, visit);
                }
                2 => pending = Some(data.to_vec()),
                3 | 4 => {
                    if let Some(mut bits) = pending.take() {
                        if bits.len() + size > MAX_BLOCK {
                            continue;
                        }
                        bits.extend_from_slice(data);
                        if kind == 4 {
                            batch(&bits, visit);
                        } else {
                            pending = Some(bits);
                        }
                    }
                }
                _ => return,
            }
        }
    }
}

fn block(file: &mut fs::File, handle: &mut &[u8]) -> Option<Vec<u8>> {
    let pos = varint(handle)?;
    let size = usize::try_from(varint(handle)?).ok()?;
    if size > MAX_BLOCK {
        return None;
    }
    file.seek(SeekFrom::Start(pos)).ok()?;
    let mut data = vec![0; size + 5];
    file.read_exact(&mut data).ok()?;
    if !valid_crc(crc32c::crc32c(&data[..=size]), &data[size + 1..]) {
        return None;
    }
    let kind = data[size];
    data.truncate(size);
    match kind {
        0 => Some(data),
        1 if snap::raw::decompress_len(&data).ok()? <= MAX_BLOCK => {
            snap::raw::Decoder::new().decompress_vec(&data).ok()
        }
        _ => None,
    }
}

fn entries(data: &[u8], mut visit: impl FnMut(&[u8], &[u8]) -> bool) -> Option<()> {
    let last = data.len().checked_sub(4)?;
    let restarts = u32::from_le_bytes(data[last..].try_into().ok()?) as usize;
    let mut b = &data[..last.checked_sub(restarts.checked_mul(4)?)?];
    let mut key = Vec::new();
    while !b.is_empty() {
        let shared = usize::try_from(varint(&mut b)?).ok()?;
        let suffix = usize::try_from(varint(&mut b)?).ok()?;
        let len = usize::try_from(varint(&mut b)?).ok()?;
        if shared > key.len() || suffix > 8192 || shared > 8192 {
            return None;
        }
        key.truncate(shared);
        key.extend_from_slice(b.get(..suffix)?);
        let (val, rest) = b[suffix..].split_at_checked(len)?;
        if !visit(&key, val) {
            break;
        }
        b = rest;
    }
    Some(())
}

fn table(mut file: fs::File, visit: &mut Visit<'_>) -> Option<()> {
    file.seek(SeekFrom::End(-48)).ok()?;
    let mut footer = [0; 48];
    file.read_exact(&mut footer).ok()?;
    if footer[40..] != 0xdb4775248b80fb57u64.to_le_bytes() {
        return None;
    }
    let mut handles = &footer[..40];
    varint(&mut handles)?;
    varint(&mut handles)?;
    let index = block(&mut file, &mut handles)?;
    entries(&index, |end, mut handle| {
        if end < b"!pl#".as_slice() {
            return true;
        }
        if let Some(data) = block(&mut file, &mut handle) {
            entries(&data, |key, val| {
                if key.starts_with(b"!pl#") && key.len() > 8 {
                    let (k, tag) = key.split_at(key.len() - 8);
                    let seq = u64::from_le_bytes(tag.try_into().unwrap()) >> 8;
                    visit(seq, k, if tag[0] == 1 { val } else { &[] });
                }
                key < b"!pl$".as_slice()
            });
        }
        end < b"!pl$".as_slice()
    })
}

pub(super) fn read(dir: &Path, mut visit: impl FnMut(u64, &[u8], &[u8])) {
    let Ok(files) = fs::read_dir(dir) else { return };
    for entry in files.flatten().take(1024) {
        let path = entry.path();
        let Some(ext @ ("ldb" | "log")) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(file) = fs::File::open(&path) else { continue };
        if ext == "ldb" {
            table(file, &mut visit);
        } else {
            let mut log = Vec::new();
            if file.take(16 << 20).read_to_end(&mut log).is_ok() {
                journal(&log, &mut visit);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compressed_table_preserves_sequence_and_shared_prefix() {
        use std::io::Write;
        fn put_block(file: &mut fs::File, data: &[u8], kind: u8) {
            file.write_all(data).unwrap();
            file.write_all(&[kind]).unwrap();
            let crc = crc32c::crc32c_append(crc32c::crc32c(data), &[kind]);
            file.write_all(&crc.rotate_right(15).wrapping_add(0xa282ead8).to_le_bytes())
                .unwrap();
        }
        let path = std::env::temp_dir().join(format!("larpstation-table-{}", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut data = vec![];
        for i in 0..2u8 {
            let shared = i * 4;
            data.extend([shared, 13 - shared, 1]);
            data.extend_from_slice(&b"!pl#"[shared as usize..]);
            data.push(b'a' + i);
            data.extend_from_slice(&(1u64 + ((i as u64 + 1) << 8)).to_le_bytes());
            data.push(b'x');
        }
        data.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
        let bytes = snap::raw::Encoder::new().compress_vec(&data).unwrap();
        put_block(&mut file, &bytes, 1);
        let index = [0, 1, 2, b'z', 0, bytes.len() as u8, 0, 0, 0, 0, 1, 0, 0, 0];
        put_block(&mut file, &index, 0);
        let mut footer = [0; 48];
        footer[2] = bytes.len() as u8 + 5;
        footer[3] = index.len() as u8;
        footer[40..].copy_from_slice(&0xdb4775248b80fb57u64.to_le_bytes());
        file.write_all(&footer).unwrap();
        let mut found = vec![];
        table(file, &mut |seq, key, _| found.push((seq, key.to_vec()))).unwrap();
        assert_eq!(found, [(1, b"!pl#a".to_vec()), (2, b"!pl#b".to_vec())]);
    }

    #[test]
    fn truncated_or_corrupt_record_does_not_publish_a_playlist() {
        let data = b"\x01\0\0\0\0\0\0\0\x01\0\0\0\x01\x04!pl#\x01x";
        let mut record = vec![0, 0, 0, 0, data.len() as u8, 0, 1];
        record.extend_from_slice(data);
        let crc = crc32c::crc32c(&record[6..])
            .rotate_right(15)
            .wrapping_add(0xa282ead8);
        record[..4].copy_from_slice(&crc.to_le_bytes());
        let mut calls = 0;
        let mut visit = |_: u64, _: &[u8], _: &[u8]| calls += 1;
        journal(&record, &mut visit);
        journal(&record[..record.len() - 1], &mut visit);
        record[0] ^= 1;
        journal(&record, &mut visit);
        assert_eq!(calls, 1);
    }
}
