//! Reads a large file in blocks through a capped cache, without mmap.

use rustix::fs::{Mode, OFlags};
use std::{collections::HashMap, fs::File, io, os::unix::fs::FileExt, path::Path, rc::Rc};

pub const BLOCK: usize = 64 * 1024;

/// Opens `path`, preferring a private copy-on-write snapshot that other
/// programs cannot change. The snapshot has no name and vanishes on close.
pub fn open(path: &Path) -> io::Result<(File, bool)> {
    let file = File::open(path)?;
    let real = path.canonicalize()?;
    let dir = real.parent().unwrap_or(Path::new("/"));
    let snapshot = rustix::fs::open(
        dir,
        OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )
    .and_then(|fd| rustix::fs::ioctl_ficlone(&fd, &file).map(|()| File::from(fd)));
    Ok(match snapshot {
        Ok(s) => (s, true),
        Err(_) => (file, false),
    })
}

/// Fast change-detection hash. Not meant to resist deliberate collisions.
pub fn hash(data: &[u8]) -> u64 {
    let mut h = data.len() as u64;
    let (words, rest) = data.as_chunks::<8>();
    for w in words {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(*w)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    for b in rest {
        h = (h.rotate_left(5) ^ u64::from(*b)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h
}

/// Reads block `n`, or an error if the file is now shorter than expected.
pub fn read_block(file: &File, len: u64, n: u64) -> io::Result<Vec<u8>> {
    let start = n * BLOCK as u64;
    let mut buf = vec![0; (len - start).min(BLOCK as u64) as usize];
    file.read_exact_at(&mut buf, start)?;
    Ok(buf)
}

pub struct BlockCache {
    file: File,
    len: u64,
    max_blocks: usize,
    blocks: HashMap<u64, (Rc<[u8]>, u64)>,
    clock: u64,
}

impl BlockCache {
    pub fn new(file: File, len: u64, max_bytes: usize) -> Self {
        Self { file, len, max_blocks: (max_bytes / BLOCK).max(2), blocks: HashMap::new(), clock: 0 }
    }

    /// `expected` is the hash recorded when the file was first read.
    pub fn block(&mut self, n: u64, expected: Option<u64>) -> io::Result<Rc<[u8]>> {
        self.clock += 1;
        if let Some((data, used)) = self.blocks.get_mut(&n) {
            *used = self.clock;
            return Ok(data.clone());
        }
        let data = read_block(&self.file, self.len, n)?;
        if expected.is_some_and(|e| e != hash(&data)) {
            return Err(io::Error::other("file was changed by another program"));
        }
        if self.blocks.len() >= self.max_blocks {
            let oldest = self.blocks.iter().min_by_key(|(_, v)| v.1).map(|(k, _)| *k);
            self.blocks.remove(&oldest.unwrap());
        }
        let data: Rc<[u8]> = data.into();
        self.blocks.insert(n, (data.clone(), self.clock));
        Ok(data)
    }

    #[cfg(test)]
    pub fn cached_blocks(&self) -> usize {
        self.blocks.len()
    }
}
