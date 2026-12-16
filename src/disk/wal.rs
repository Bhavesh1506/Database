//! One synchronized pending file becomes the sole replay authority by rename.
use super::*;
use std::{
    fs,
    hash::{BuildHasher, RandomState},
    path::PathBuf,
};

const MAGIC: &[u8; 8] = b"STRATWAL";
const HEADER_LEN: usize = 64;
const RECORD: usize = 16 + PAGE_SIZE;
const TRAILER: usize = 24;
const BAD: Error = Error::Corrupt("invalid published WAL");
type Identity = [u8; 16];

#[cfg(test)]
thread_local! {static FAULT:std::cell::RefCell<(String,bool)>=Default::default();}
#[cfg(test)]
pub(super) fn arm(name: &str, exit: bool) {
    FAULT.with_borrow_mut(|f| *f = (name.into(), exit));
}
fn boundary(_name: &str) -> Result<()> {
    #[cfg(test)]
    FAULT.with_borrow_mut(|f| -> Result<()> {
        if f.0 == _name {
            if f.1 {
                std::process::exit(75);
            }
            f.0.clear();
            return Err(std::io::Error::other(_name.to_owned()).into());
        }
        Ok(())
    })?;
    Ok(())
}
fn write(file: &mut File, b: &[u8], _point: &str) -> Result<()> {
    #[cfg(test)]
    if FAULT.with_borrow(|f| f.0 == _point) {
        let cut = if _point == "image" {
            RECORD + RECORD / 2
        } else {
            b.len() / 2
        };
        file.write_all(&b[..cut])?;
        boundary(_point)?;
    }
    Ok(file.write_all(b)?)
}
fn directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path.parent().ok_or(BAD)?)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
pub(super) fn handle(path: &Path, kind: FileKind, create: bool) -> Result<File> {
    let relational = matches!(kind, FileKind::Relational);
    if relational && create && path.with_added_extension("wal").try_exists()? {
        return Err(BAD);
    }
    let mut options = File::options();
    options.read(true).write(true).create_new(create);
    #[cfg(windows)]
    if relational {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    if relational {
        #[cfg(test)]
        let _probe = super::crash::SPAWN.read().unwrap();
        file.try_lock().map_err(std::io::Error::from)?;
    }
    Ok(file)
}
fn number<const N: usize>(b: &[u8], i: usize) -> Result<[u8; N]> {
    b.get(i..i + N).and_then(|s| s.try_into().ok()).ok_or(BAD)
}
fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(number(b, i)?))
}
fn u64_at(b: &[u8], i: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(number(b, i)?))
}
fn header(identity: Identity, generation: u64, count: u32) -> Block {
    let mut b = metadata(count, FileKind::Relational);
    put_short(&mut b, 8, 2);
    b[20..36].copy_from_slice(&identity);
    b[36..44].copy_from_slice(&generation.to_le_bytes());
    seal(&mut b);
    b
}
fn size(count: u32) -> u64 {
    (u64::from(count) + 1) * PAGE_SIZE as u64
}
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(14695981039346656037, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(1099511628211)
    })
}
fn append_record(out: &mut Vec<u8>, id: u32, b: &Block) {
    out.extend(1u32.to_le_bytes());
    out.extend((RECORD as u32).to_le_bytes());
    out.extend(id.to_le_bytes());
    out.extend(word(b, 16).to_le_bytes());
    out.extend_from_slice(b);
}

#[derive(Clone)]
pub(super) struct Log {
    path: PathBuf,
    identity: Identity,
    pub(super) generation: u64,
}
impl Log {
    // Called only after the process owner has recovered, under a session lease.
    pub(super) fn attach(&self, file: &mut File) -> Result<(Self, u32)> {
        let mut b = [0; PAGE_SIZE];
        file.rewind()?;
        file.read_exact(&mut b)?;
        let count = word(&b, 12);
        let generation = u64_at(&b, 36)?;
        if self.path.try_exists()?
            || generation < self.generation
            || b != header(self.identity, generation, count)
            || file.metadata()?.len() != size(count)
        {
            return Err(Error::RecoveryRequired(
                "unexpected database identity, generation, size or WAL",
            ));
        }
        let mut log = self.clone();
        log.generation = generation;
        Ok((log, count))
    }
    fn pending(&self) -> PathBuf {
        self.path.with_added_extension(format!(
            "{:032x}.pending",
            u128::from_le_bytes(self.identity)
        ))
    }
    pub(super) fn create(path: &Path, file: &mut File) -> Result<Self> {
        let mut identity = [0; 16];
        for part in identity.as_chunks_mut::<8>().0 {
            part.copy_from_slice(&RandomState::new().hash_one(0u64).to_le_bytes());
        }
        file.write_all(&header(identity, 0, 0))?;
        file.sync_all()?;
        let path = path.canonicalize()?.with_added_extension("wal");
        directory(&path)?;
        Ok(Self {
            path,
            identity,
            generation: 0,
        })
    }
    fn encode(&self, old: u32, stage: &Stage, id: u64) -> Result<Vec<u8>> {
        let n = stage.images.len() + 1;
        if id <= self.generation || n > MAX_PAGES + 1 || old > stage.count {
            return Err(BAD);
        }
        let mut out = Vec::with_capacity(HEADER_LEN + RECORD * n + TRAILER);
        out.extend(MAGIC);
        out.extend(1u32.to_le_bytes());
        out.extend((HEADER_LEN as u32).to_le_bytes());
        out.extend(self.identity);
        out.extend(self.generation.to_le_bytes());
        out.extend(id.to_le_bytes());
        out.extend((n as u32).to_le_bytes());
        out.extend(old.to_le_bytes());
        out.extend(size(stage.count).to_le_bytes());
        append_record(&mut out, 0, &header(self.identity, id, stage.count));
        for (&page, image) in &stage.images {
            append_record(&mut out, page.0, image);
        }
        out.extend(2u32.to_le_bytes());
        out.extend((TRAILER as u32).to_le_bytes());
        out.extend(id.to_le_bytes());
        out.extend(checksum(&out).to_le_bytes());
        Ok(out)
    }
    pub(super) fn commit(
        &mut self,
        file: &mut File,
        old: u32,
        stage: &Stage,
        id: u64,
    ) -> Result<u64> {
        let mut outcome = "aborted before publication";
        let result = (|| {
            if self.path.try_exists()? {
                return Err(BAD);
            }
            let bytes = timed!("wal_encode", self.encode(old, stage, id))?;
            let pending = self.pending();
            boundary("create")?;
            let mut w = File::create_new(&pending)?;
            write(&mut w, &bytes[..HEADER_LEN], "header")?;
            let end = bytes.len() - TRAILER;
            write(&mut w, &bytes[HEADER_LEN..end], "image")?;
            write(&mut w, &bytes[end..], "commit")?;
            boundary("wal_sync")?;
            timed!("wal_sync", w.sync_all())?;
            drop(w);
            boundary("rename")?;
            outcome = "uncertain publication";
            fs::rename(pending, &self.path)?;
            boundary("published")?;
            directory(&self.path)?;
            outcome = "committed, checkpoint incomplete";
            boundary("durable")?;
            self.install(file, stage, id, false)?;
            self.generation = id;
            Ok(bytes.len() as u64)
        })();
        result.map_err(|cause| Error::CommitFailed {
            outcome,
            cause: Box::new(cause),
        })
    }
    fn install(&self, file: &mut File, stage: &Stage, id: u64, replay: bool) -> Result<()> {
        file.set_len(size(stage.count))?;
        boundary("resize")?;
        for (&page, image) in &stage.images {
            file.seek(SeekFrom::Start(offset(page)))?;
            let point = if replay { "replay" } else { "page" };
            #[cfg(test)]
            let point = FAULT.with_borrow(|fault| match fault.0.as_str() {
                "index" if image.windows(4).any(|w| w == b"IDX1") => "index",
                "catalog" if image.windows(4).any(|w| w == b"TAB1") => "catalog",
                _ => point,
            });
            write(file, &image[..], point)?;
        }
        // Leave the immutable identity untouched even during a header tear.
        let h = header(self.identity, id, stage.count);
        file.seek(SeekFrom::Start(12))?;
        write(file, &h[12..20], "metadata")?;
        file.seek(SeekFrom::Start(36))?;
        file.write_all(&h[36..44])?;
        boundary("db_sync")?;
        timed!("db_sync", file.sync_all())?;
        boundary("checkpoint")?;
        fs::remove_file(&self.path)?;
        boundary("removed")?;
        directory(&self.path)
    }
    pub(super) fn recover(path: &Path, file: &mut File) -> Result<(Self, u32)> {
        let mut main = [0; PAGE_SIZE];
        file.read_exact(&mut main)?;
        if &main[..8] != b"STRATARE" {
            return Err(Error::WrongFormat);
        }
        if short(&main, 8) != 2 {
            return Err(Error::UnsupportedVersion(short(&main, 8)));
        }
        let identity = number(&main, 20)?;
        if identity == [0; 16] {
            return Err(BAD);
        }
        let mut log = Self {
            path: path.canonicalize()?.with_added_extension("wal"),
            identity,
            generation: u64_at(&main, 36)?,
        };
        let pending = log.pending();
        let count = if log.path.try_exists()? {
            let cap = HEADER_LEN + RECORD * (MAX_PAGES + 1) + TRAILER;
            let mut bytes = Vec::new();
            File::open(&log.path)?
                .take((cap + 1) as u64)
                .read_to_end(&mut bytes)?;
            let (stage, id) = log.validate(&bytes, &main, file.metadata()?.len())?;
            directory(&log.path)?;
            log.install(file, &stage, id, true)?;
            log.generation = id;
            stage.count
        } else {
            let count = word(&main, 12);
            if main != header(identity, log.generation, count) {
                return Err(Error::Corrupt("invalid relational header"));
            }
            count
        };
        if pending.try_exists()? {
            // Reserved per-database work file. A pending log never authorizes redo.
            fs::remove_file(pending)?;
            directory(&log.path)?;
        }
        Ok((log, count))
    }
    fn validate(&self, b: &[u8], main: &Block, len: u64) -> Result<(Stage, u64)> {
        if b.get(..8) != Some(MAGIC)
            || u32_at(b, 8)? != 1
            || u32_at(b, 12)? != 64
            || number::<16>(b, 16)? != self.identity
        {
            return Err(BAD);
        }
        let prev = u64_at(b, 32)?;
        let id = u64_at(b, 40)?;
        let n = u32_at(b, 48)? as usize;
        let old = u32_at(b, 52)?;
        if !(2..=MAX_PAGES + 1).contains(&n) || id <= prev {
            return Err(BAD);
        }
        let end = HEADER_LEN + n * RECORD;
        if b.len() != end + TRAILER
            || u32_at(b, end)? != 2
            || u32_at(b, end + 4)? != 24
            || u64_at(b, end + 8)? != id
            || u64_at(b, end + 16)? != checksum(&b[..end + 16])
        {
            return Err(BAD);
        }
        let count = u32_at(b, HEADER_LEN + 16 + 12)?;
        if old > count || size(count) != u64_at(b, 56)? || !(size(old)..=size(count)).contains(&len)
        {
            return Err(BAD);
        }
        let before = header(self.identity, prev, old);
        let after = header(self.identity, id, count);
        // A valid header must identify exactly this transaction or its predecessor.
        if *main != before
            && *main != after
            && (*main == header(self.identity, self.generation, word(main, 12))
                || (0..PAGE_SIZE).any(|i| main[i] != before[i] && main[i] != after[i]))
        {
            return Err(BAD);
        }
        let mut stage = Stage {
            count,
            ..Default::default()
        };
        let mut last = 0;
        let mut added = 0;
        for (i, r) in b[HEADER_LEN..end]
            .as_chunks::<RECORD>()
            .0
            .iter()
            .enumerate()
        {
            let page = u32_at(r, 8)?;
            let image: Block = number(r, 16)?;
            if u32_at(r, 0)? != 1
                || u32_at(r, 4)? != RECORD as u32
                || u32_at(r, 12)? != word(&image, 16)
            {
                return Err(BAD);
            }
            if i == 0 {
                if page != 0 || image != after {
                    return Err(BAD);
                }
                continue;
            }
            if page <= last || page > count {
                return Err(BAD);
            }
            last = page;
            if page > old {
                added += 1;
            }
            SlottedPage::decode(PageId(page), image)?;
            stage.images.insert(PageId(page), Rc::new(image));
        }
        if added != count - old {
            return Err(BAD);
        }
        Ok((stage, id))
    }
}

pub(super) fn upgrade(source: &Path, target: &Path) -> Result<()> {
    let mut old = handle(source, FileKind::Relational, false)?;
    if source.with_added_extension("wal").try_exists()? {
        return Err(BAD);
    }
    let mut block = [0; PAGE_SIZE];
    old.read_exact(&mut block)?;
    let count = parse_metadata(&block, FileKind::Relational)?;
    if old.metadata()?.len() != size(count) {
        return Err(BAD);
    }
    let mut new = handle(target, FileKind::Relational, true)?;
    let log = Log::create(target, &mut new)?;
    for n in 1..=count {
        old.read_exact(&mut block)?;
        SlottedPage::decode(PageId(n), block)?;
        new.write_all(&block)?;
    }
    new.rewind()?;
    new.write_all(&header(log.identity, 0, count))?;
    new.sync_all()?;
    Ok(())
}
