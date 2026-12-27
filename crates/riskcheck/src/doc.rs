//! Read-only document with a sparse line index: one entry per 64 KB block.

use crate::source::{self, BLOCK, BlockCache};
use std::{
    cell::RefCell,
    fs::File,
    io,
    path::Path,
    sync::{Arc, RwLock},
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Index {
    /// Newlines before block i.
    before: Vec<u64>,
    /// Block hashes, recorded only when there is no snapshot.
    hashes: Vec<u64>,
    newlines: u64,
    finished: Option<Duration>,
    error: Option<String>,
}

impl Index {
    fn add(&mut self, count: u64, hash: Option<u64>) {
        self.before.push(self.newlines);
        self.newlines += count;
        self.hashes.extend(hash);
    }
}

pub struct Doc {
    pub len: u64,
    pub snapshot: bool,
    index: Arc<RwLock<Index>>,
    cache: RefCell<BlockCache>,
    indexer: RefCell<Option<JoinHandle<()>>>,
}

fn scan(file: &File, len: u64, n: u64, snapshot: bool) -> io::Result<(u64, Option<u64>)> {
    let data = source::read_block(file, len, n)?;
    let count = memchr::memchr_iter(b'\n', &data).count() as u64;
    Ok((count, (!snapshot).then(|| source::hash(&data))))
}

impl Doc {
    pub fn open(path: &Path, cache_bytes: usize) -> io::Result<Self> {
        let (file, snapshot) = source::open(path)?;
        let len = file.metadata()?.len();
        let blocks = len.div_ceil(BLOCK as u64);
        let mut index = Index::default();
        // Block 0 is indexed right away so the first screen never waits.
        if blocks > 0 {
            let (count, hash) = scan(&file, len, 0, snapshot)?;
            index.add(count, hash);
        }
        let index = Arc::new(RwLock::new(index));
        let (shared, reader) = (index.clone(), file.try_clone()?);
        let indexer = std::thread::spawn(move || {
            let start = Instant::now();
            for n in 1..blocks {
                match scan(&reader, len, n, snapshot) {
                    Ok((count, hash)) => shared.write().unwrap().add(count, hash),
                    Err(e) => {
                        shared.write().unwrap().error = Some(e.to_string());
                        return;
                    }
                }
            }
            shared.write().unwrap().finished = Some(start.elapsed());
        });
        Ok(Self {
            len,
            snapshot,
            index,
            cache: BlockCache::new(file, len, cache_bytes).into(),
            indexer: Some(indexer).into(),
        })
    }

    pub fn wait(&self) {
        if let Some(t) = self.indexer.borrow_mut().take() {
            t.join().unwrap();
        }
    }

    pub fn index_time(&self) -> Option<Duration> {
        let index = self.index.read().unwrap();
        assert!(index.error.is_none(), "indexing failed: {:?}", index.error);
        index.finished
    }

    /// Lines found so far.
    pub fn lines(&self) -> u64 {
        self.index.read().unwrap().newlines + 1
    }

    fn block(&self, n: u64) -> io::Result<std::rc::Rc<[u8]>> {
        let expected = self.index.read().unwrap().hashes.get(n as usize).copied();
        self.cache.borrow_mut().block(n, expected)
    }

    /// Start of `line`, or None if it is past the end or not indexed yet.
    pub fn line_start(&self, line: u64) -> io::Result<Option<u64>> {
        if line == 0 {
            return Ok(Some(0));
        }
        let (block, skip) = {
            let index = self.index.read().unwrap();
            if line > index.newlines {
                return Ok(None);
            }
            let b = index.before.partition_point(|c| *c < line) - 1;
            (b as u64, line - index.before[b] - 1)
        };
        let data = self.block(block)?;
        let pos = memchr::memchr_iter(b'\n', &data).nth(skip as usize);
        pos.map(|p| Some(block * BLOCK as u64 + p as u64 + 1))
            .ok_or_else(|| io::Error::other("file was changed by another program"))
    }

    /// Up to `max` bytes of `line`, starting `skip` bytes into it. Never reads
    /// the whole line, so a 1 GB line costs no more than a short one.
    pub fn line_part(&self, line: u64, skip: u64, max: usize) -> io::Result<Option<Vec<u8>>> {
        let Some(start) = self.line_start(line)? else {
            return Ok(None);
        };
        let end = self.line_start(line + 1)?.map_or(self.len, |e| e - 1);
        let mut pos = (start + skip).min(end);
        let stop = end.min(pos + max as u64);
        let mut out = Vec::with_capacity((stop - pos) as usize);
        while pos < stop {
            let data = self.block(pos / BLOCK as u64)?;
            let from = (pos % BLOCK as u64) as usize;
            let to = data.len().min(from + (stop - pos) as usize);
            out.extend_from_slice(&data[from..to]);
            pos += (to - from) as u64;
        }
        if let Some(nl) = memchr::memchr(b'\n', &out) {
            out.truncate(nl); // only while the next line is not indexed yet
        }
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::FileExt, path::PathBuf};

    fn temp(dir: &str, name: &str, data: &[u8]) -> PathBuf {
        let p = Path::new(dir).join(format!("riskcheck-{}-{name}", std::process::id()));
        fs::write(&p, data).unwrap();
        p
    }

    fn sample() -> (Vec<String>, Vec<u8>) {
        let lines: Vec<String> = (0..60_000u64)
            .map(|i| format!("{i} {}", "x".repeat((i * 7919 % 97) as usize)))
            .collect();
        let bytes = lines.join("\n").into_bytes();
        (lines, bytes)
    }

    const DISK: &str = env!("CARGO_MANIFEST_DIR"); // on the project's own disk
    const NO_REFLINK: &str = "/dev/shm"; // tmpfs has no snapshot support

    #[test]
    fn every_line_matches_and_cache_stays_capped() {
        let (lines, bytes) = sample();
        let p = temp(NO_REFLINK, "lines", &bytes);
        let doc = Doc::open(&p, 4 * BLOCK).unwrap();
        fs::remove_file(&p).unwrap();
        doc.wait();
        assert_eq!(doc.lines(), lines.len() as u64);
        for (i, l) in lines.iter().enumerate() {
            assert_eq!(doc.line_part(i as u64, 0, 4096).unwrap().unwrap(), l.as_bytes());
        }
        assert!(doc.line_part(lines.len() as u64, 0, 10).unwrap().is_none());
        assert!(doc.cache.borrow().cached_blocks() <= 4);
    }

    #[test]
    fn snapshot_is_immune_to_overwrite_and_truncate() {
        let (lines, bytes) = sample();
        let p = temp(DISK, "snap", &bytes);
        let doc = Doc::open(&p, 2 * BLOCK).unwrap();
        fs::write(&p, b"gone").unwrap();
        fs::remove_file(&p).unwrap();
        doc.wait();
        assert!(doc.snapshot, "expected snapshot support on the project disk");
        for i in [0, 30_000, 59_999] {
            assert_eq!(doc.line_part(i, 0, 4096).unwrap().unwrap(), lines[i as usize].as_bytes());
        }
    }

    #[test]
    fn without_snapshot_changes_are_detected() {
        let (_, bytes) = sample();
        for truncate in [false, true] {
            let p = temp(NO_REFLINK, &format!("fallback{truncate}"), &bytes);
            let doc = Doc::open(&p, 2 * BLOCK).unwrap();
            assert!(!doc.snapshot);
            doc.wait();
            let f = File::options().write(true).open(&p).unwrap();
            if truncate {
                f.set_len(10).unwrap();
            } else {
                f.write_all_at(b"CHANGED", bytes.len() as u64 / 2).unwrap();
            }
            let failed = (0..60_000).step_by(100).any(|i| doc.line_part(i, 0, 100).is_err());
            fs::remove_file(&p).unwrap();
            assert!(failed, "change went unnoticed (truncate={truncate})");
        }
    }
}
