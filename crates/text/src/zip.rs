//! Just enough of zip to open an e-book: stored and deflated files.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use crate::TextError;

/// The largest file taken out: a chapter is never near this, and a crafted
/// file cannot fill the memory.
const MOST_BYTES: usize = 32 << 20;
/// The list of files at the end: a million names would fit.
const MOST_LIST_BYTES: u64 = 64 << 20;
/// The end record, and the longest comment that can follow it.
const END_BYTES: u64 = 22 + 65_535;

const DAMAGED: TextError = TextError::Damaged("e-book");

/// An open zip file.
#[derive(Debug)]
pub(crate) struct Zip {
    file: File,
    entries: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    method: u16,
    locked: bool,
    packed: u64,
    at: u64,
}

impl Zip {
    pub(crate) fn open(path: &Path) -> Result<Self, TextError> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        let from = length.saturating_sub(END_BYTES);
        let tail = bytes(&mut file, from, length - from)?;
        let end = tail
            .windows(4)
            .rposition(|w| w == b"PK\x05\x06")
            .filter(|end| end + 22 <= tail.len())
            .ok_or(DAMAGED)?;
        let list_bytes = u64::from(u32_at(&tail, end + 12)?);
        let list_at = u64::from(u32_at(&tail, end + 16)?);
        if list_bytes > MOST_LIST_BYTES || list_at + list_bytes > length {
            return Err(DAMAGED);
        }
        let list = bytes(&mut file, list_at, list_bytes)?;
        let mut entries = BTreeMap::new();
        let mut at = 0;
        while list.get(at..at + 4) == Some(b"PK\x01\x02") {
            let name_bytes = usize::from(u16_at(&list, at + 28)?);
            let more = usize::from(u16_at(&list, at + 30)?) + usize::from(u16_at(&list, at + 32)?);
            let name = list.get(at + 46..at + 46 + name_bytes).ok_or(DAMAGED)?;
            let entry = Entry {
                method: u16_at(&list, at + 10)?,
                locked: u16_at(&list, at + 8)? & 1 == 1,
                packed: u64::from(u32_at(&list, at + 20)?),
                at: u64::from(u32_at(&list, at + 42)?),
            };
            entries.insert(String::from_utf8_lossy(name).into_owned(), entry);
            at += 46 + name_bytes + more;
        }
        Ok(Self { file, entries })
    }

    /// One file's bytes; `None` if there is no such file.
    pub(crate) fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>, TextError> {
        let Some(entry) = self.entries.get(name).copied() else {
            return Ok(None);
        };
        if entry.locked {
            return Err(TextError::Locked);
        }
        if entry.packed > MOST_BYTES as u64 {
            return Err(DAMAGED);
        }
        // The file's own header can have a longer extra field than the list.
        let header = bytes(&mut self.file, entry.at, 30)?;
        if !header.starts_with(b"PK\x03\x04") {
            return Err(DAMAGED);
        }
        let skip = 30 + u64::from(u16_at(&header, 26)?) + u64::from(u16_at(&header, 28)?);
        let packed = bytes(&mut self.file, entry.at + skip, entry.packed)?;
        match entry.method {
            0 => Ok(Some(packed)),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, MOST_BYTES)
                .map(Some)
                .map_err(|_| DAMAGED),
            _ => Err(DAMAGED),
        }
    }
}

fn bytes(file: &mut File, at: u64, count: u64) -> Result<Vec<u8>, TextError> {
    file.seek(SeekFrom::Start(at))?;
    let mut read = Vec::new();
    file.take(count).read_to_end(&mut read)?;
    if read.len() as u64 == count {
        Ok(read)
    } else {
        Err(DAMAGED)
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, TextError> {
    let found = bytes.get(at..at + 2).ok_or(DAMAGED)?;
    Ok(u16::from_le_bytes([found[0], found[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, TextError> {
    let found = bytes.get(at..at + 4).ok_or(DAMAGED)?;
    Ok(u32::from_le_bytes([found[0], found[1], found[2], found[3]]))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A zip file with these files; every second one is deflated.
    pub(crate) fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut list = Vec::new();
        for (i, (name, text)) in files.iter().enumerate() {
            let (method, packed) = if i % 2 == 0 {
                (0_u16, text.as_bytes().to_vec())
            } else {
                let packed = miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 6);
                (8, packed)
            };
            let at = u32::try_from(out.len()).unwrap();
            let sizes = [packed.len(), text.len()].map(|n| u32::try_from(n).unwrap());
            let name_bytes = u16::try_from(name.len()).unwrap();
            let mut common = Vec::new();
            for v in [20, 0, method, 0, 0] {
                common.extend(v.to_le_bytes());
            }
            common.extend(0_u32.to_le_bytes());
            common.extend(sizes[0].to_le_bytes());
            common.extend(sizes[1].to_le_bytes());
            common.extend(name_bytes.to_le_bytes());
            common.extend(0_u16.to_le_bytes());
            out.extend(b"PK\x03\x04");
            out.extend(&common);
            out.extend(name.as_bytes());
            out.extend(packed);
            list.extend(b"PK\x01\x02\x14\x00");
            list.extend(&common);
            list.extend([0; 10]);
            list.extend(at.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let count = u16::try_from(files.len()).unwrap();
        let at = u32::try_from(out.len()).unwrap();
        out.extend(&list);
        out.extend(b"PK\x05\x06\x00\x00\x00\x00");
        out.extend(count.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(u32::try_from(list.len()).unwrap().to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend(0_u16.to_le_bytes());
        out
    }

    #[test]
    fn stored_and_deflated_files_come_out_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.zip");
        let long = "easy run ".repeat(500);
        std::fs::write(&path, zipped(&[("a", "one"), ("b/c", &long)])).unwrap();
        let mut zip = Zip::open(&path).unwrap();
        assert_eq!(zip.get("a").unwrap().unwrap(), b"one");
        assert_eq!(zip.get("b/c").unwrap().unwrap(), long.as_bytes());
        assert_eq!(zip.get("d").unwrap(), None);
    }

    #[test]
    fn a_damaged_file_is_an_error_wherever_it_is_cut() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.zip");
        let whole = zipped(&[("a", "one"), ("b", "two two two two")]);
        for cut in 0..whole.len() {
            std::fs::write(&path, &whole[..cut]).unwrap();
            assert!(Zip::open(&path).is_err(), "cut at {cut}");
        }
        // Any one byte changed: an answer or an error, never a panic.
        for at in 0..whole.len() {
            let mut broken = whole.clone();
            broken[at] ^= 0xff;
            std::fs::write(&path, &broken).unwrap();
            if let Ok(mut zip) = Zip::open(&path) {
                let _ = (zip.get("a"), zip.get("b"));
            }
        }
    }
}
