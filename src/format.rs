use crate::{Error, PAGE_SIZE, Result};
pub(crate) type Block = [u8; PAGE_SIZE];
pub(crate) const VERSION: u16 = 1;
pub(crate) const HEADER: usize = 20;

// Callers use fixed fields or slot offsets bounded by the validated directory.
pub(crate) fn short(b: &Block, i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
pub(crate) fn word(b: &Block, i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
pub(crate) fn put_short(b: &mut Block, i: usize, n: u16) {
    b[i..i + 2].copy_from_slice(&n.to_le_bytes());
}
pub(crate) fn put_word(b: &mut Block, i: usize, n: u32) {
    b[i..i + 4].copy_from_slice(&n.to_le_bytes());
}

fn checksum(b: &Block) -> u32 {
    b[..16]
        .iter()
        .chain(&b[HEADER..])
        .fold(2166136261u32, |h, &v| {
            (h ^ u32::from(v)).wrapping_mul(16777619)
        })
}
pub(crate) fn seal(b: &mut Block) {
    let hash = checksum(b);
    put_word(b, 16, hash);
}
pub(crate) fn verify(b: &Block, version_offset: usize) -> Result<()> {
    if checksum(b) != word(b, 16) {
        return Err(Error::Corrupt("checksum mismatch"));
    }
    let v = short(b, version_offset);
    if v != VERSION {
        return Err(Error::UnsupportedVersion(v));
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum FileKind {
    Raw,
    Relational,
}
impl FileKind {
    fn magic(self) -> &'static [u8; 8] {
        match self {
            Self::Raw => b"STRATADB",
            Self::Relational => b"STRATARE",
        }
    }
}

pub(crate) fn metadata(count: u32, kind: FileKind) -> Block {
    let mut b = [0; PAGE_SIZE];
    b[..8].copy_from_slice(kind.magic());
    put_short(&mut b, 8, VERSION);
    put_short(&mut b, 10, PAGE_SIZE as u16);
    put_word(&mut b, 12, count);
    seal(&mut b);
    b
}
pub(crate) fn parse_metadata(b: &Block, kind: FileKind) -> Result<u32> {
    verify(b, 8)?;
    if &b[..8] != kind.magic() {
        return Err(if &b[..8] == b"STRATADB" || &b[..8] == b"STRATARE" {
            Error::WrongFormat
        } else {
            Error::Corrupt("file magic")
        });
    }
    if short(b, 10) as usize != PAGE_SIZE || b[HEADER..].iter().any(|&v| v != 0) {
        return Err(Error::Corrupt("file header"));
    }
    Ok(word(b, 12))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_checksum_cannot_hide_bad_metadata() {
        for (offset, value) in [(0, 0), (10, 512), (20, 1)] {
            let mut b = metadata(1, FileKind::Raw);
            put_short(&mut b, offset, value);
            seal(&mut b);
            assert!(matches!(
                parse_metadata(&b, FileKind::Raw),
                Err(Error::Corrupt(_))
            ));
        }
        let mut b = metadata(1, FileKind::Raw);
        put_short(&mut b, 8, 2);
        seal(&mut b);
        assert!(matches!(
            parse_metadata(&b, FileKind::Raw),
            Err(Error::UnsupportedVersion(2))
        ));
    }
}
