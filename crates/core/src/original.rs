//! The text a document was opened with: in memory for normal files, or read
//! on demand in blocks for large ones. Never changes after opening.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs::File,
    io,
    os::unix::fs::FileExt,
    sync::{Arc, Mutex, OnceLock, RwLock, mpsc},
};

/// Read and cache unit for large files.
pub const BLOCK: usize = 64 * 1024;
/// Line index spacing for text held in memory.
const MEMORY_STEP: usize = 4 * 1024;

thread_local!(static NONBLOCKING: Cell<bool> = const { Cell::new(false) });

/// Runs `f` so that reads of uncached blocks fail with `WouldBlock` and are
/// loaded in the background instead. Used while drawing.
pub fn nonblocking<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            NONBLOCKING.set(self.0);
        }
    }
    let _restore = Restore(NONBLOCKING.replace(true));
    f()
}

pub fn changed_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the file was changed by another program")
}

type Notify = Box<dyn Fn() + Send + Sync>;

struct Cache {
    max_blocks: usize,
    blocks: HashMap<u64, (Arc<[u8]>, u64)>,
    clock: u64,
}

struct Disk {
    file: RwLock<File>,
    /// True if no other program can change what `file` contains.
    private: bool,
    cache: Mutex<Cache>,
    wanted: Mutex<HashSet<u64>>,
    loader: OnceLock<mpsc::Sender<u64>>,
    notify: OnceLock<Notify>,
}

enum Data {
    Memory(Vec<u8>),
    Disk(Disk),
}

/// Sparse line index: one entry per step instead of one per line.
#[derive(Default)]
struct Index {
    /// Newlines before step i.
    before: Vec<u64>,
    newlines: u64,
    /// Bytes indexed so far.
    bytes: u64,
    /// Block hashes, kept only for disk files that others can change.
    hashes: Vec<u64>,
}

pub struct Original {
    data: Data,
    len: u64,
    step: usize,
    index: RwLock<Index>,
}

pub fn count_newlines(data: &[u8]) -> u64 {
    memchr::memchr_iter(b'\n', data).count() as u64
}

/// Fast change-detection hash. Not meant to resist deliberate collisions.
pub fn hash(data: &[u8]) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let (words, rest) = data.as_chunks::<8>();
    let mut h = data.len() as u64;
    for w in words {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(*w)).wrapping_mul(K);
    }
    for b in rest {
        h = (h.rotate_left(5) ^ u64::from(*b)).wrapping_mul(K);
    }
    h
}

impl Original {
    pub fn from_memory(data: Vec<u8>) -> Arc<Self> {
        let mut index = Index { bytes: data.len() as u64, ..Index::default() };
        for chunk in data.chunks(MEMORY_STEP) {
            index.before.push(index.newlines);
            index.newlines += count_newlines(chunk);
        }
        let len = data.len() as u64;
        Arc::new(Self { data: Data::Memory(data), len, step: MEMORY_STEP, index: index.into() })
    }

    /// The caller must run [`Original::index_next`] until it returns false.
    pub fn from_file(file: File, len: u64, private: bool, cache_bytes: u64) -> Arc<Self> {
        let cache = Cache {
            max_blocks: (cache_bytes as usize / BLOCK).max(4),
            blocks: HashMap::new(),
            clock: 0,
        };
        let disk = Disk {
            file: file.into(),
            private,
            cache: cache.into(),
            wanted: Mutex::default(),
            loader: OnceLock::new(),
            notify: OnceLock::new(),
        };
        Arc::new(Self { data: Data::Disk(disk), len, step: BLOCK, index: RwLock::default() })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn is_on_disk(&self) -> bool {
        matches!(self.data, Data::Disk(_))
    }

    /// Bytes whose lines are known so far.
    pub fn indexed(&self) -> u64 {
        self.index.read().unwrap().bytes
    }

    /// Indexes one more block. Returns false when everything is indexed.
    pub fn index_next(&self) -> io::Result<bool> {
        let Data::Disk(disk) = &self.data else { return Ok(false) };
        let n = self.indexed() / BLOCK as u64;
        if self.indexed() >= self.len {
            return Ok(false);
        }
        let data = self.read_block(disk, n)?;
        let mut index = self.index.write().unwrap();
        let before = index.newlines;
        index.before.push(before);
        index.newlines += count_newlines(&data);
        index.bytes += data.len() as u64;
        if !disk.private {
            index.hashes.push(hash(&data));
        }
        Ok(index.bytes < self.len)
    }

    /// Called from a background thread whenever a missing block has arrived.
    pub fn on_block_loaded(&self, notify: impl Fn() + Send + Sync + 'static) {
        if let Data::Disk(disk) = &self.data {
            let _ = disk.notify.set(Box::new(notify));
        }
    }

    /// Copies the text to a private file, so that the original may be
    /// overwritten in place without damaging the open document.
    pub fn detach(&self, private: File) -> io::Result<()> {
        let Data::Disk(disk) = &self.data else { return Ok(()) };
        for n in 0..self.len.div_ceil(BLOCK as u64) {
            private.write_all_at(&self.checked_block(disk, n)?, n * BLOCK as u64)?;
        }
        *disk.file.write().unwrap() = private;
        Ok(())
    }

    pub fn needs_detach(&self) -> bool {
        matches!(&self.data, Data::Disk(d) if !d.private)
    }

    fn read_block(&self, disk: &Disk, n: u64) -> io::Result<Vec<u8>> {
        let start = n * BLOCK as u64;
        let mut buf = vec![0; (self.len - start).min(BLOCK as u64) as usize];
        disk.file.read().unwrap().read_exact_at(&mut buf, start).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof { changed_error() } else { e }
        })?;
        Ok(buf)
    }

    fn checked_block(&self, disk: &Disk, n: u64) -> io::Result<Vec<u8>> {
        let data = self.read_block(disk, n)?;
        let expected = self.index.read().unwrap().hashes.get(n as usize).copied();
        if expected.is_some_and(|e| e != hash(&data)) {
            return Err(changed_error());
        }
        Ok(data)
    }

    fn load(&self, disk: &Disk, n: u64) -> io::Result<Arc<[u8]>> {
        let data: Arc<[u8]> = self.checked_block(disk, n)?.into();
        let mut cache = disk.cache.lock().unwrap();
        if cache.blocks.len() >= cache.max_blocks {
            let oldest = cache.blocks.iter().min_by_key(|(_, v)| v.1).map(|(k, _)| *k);
            cache.blocks.remove(&oldest.unwrap());
        }
        cache.clock += 1;
        let clock = cache.clock;
        cache.blocks.insert(n, (data.clone(), clock));
        Ok(data)
    }

    fn block(self: &Arc<Self>, disk: &Disk, n: u64) -> io::Result<Arc<[u8]>> {
        {
            let mut cache = disk.cache.lock().unwrap();
            cache.clock += 1;
            let clock = cache.clock;
            if let Some((data, used)) = cache.blocks.get_mut(&n) {
                *used = clock;
                return Ok(data.clone());
            }
        }
        if !NONBLOCKING.get() {
            return self.load(disk, n);
        }
        if disk.wanted.lock().unwrap().insert(n) {
            let loader = disk.loader.get_or_init(|| self.start_loader());
            let _ = loader.send(n);
        }
        Err(io::ErrorKind::WouldBlock.into())
    }

    /// The thread ends when the document is closed.
    fn start_loader(self: &Arc<Self>) -> mpsc::Sender<u64> {
        let (tx, rx) = mpsc::channel::<u64>();
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || {
            while let Ok(n) = rx.recv() {
                let Some(this) = weak.upgrade() else { return };
                let Data::Disk(disk) = &this.data else { return };
                // On failure the block stays "wanted", so drawing does not
                // retry forever; any blocking read reports the error.
                if this.load(disk, n).is_ok() {
                    disk.wanted.lock().unwrap().remove(&n);
                }
                if let Some(notify) = disk.notify.get() {
                    notify();
                }
            }
        });
        tx
    }

    /// Passes the bytes of `start..start + len` to `f` in slices until it
    /// returns false. Returns false if `f` stopped early.
    pub fn slices(
        self: &Arc<Self>,
        start: u64,
        len: u64,
        f: &mut dyn FnMut(&[u8]) -> bool,
    ) -> io::Result<bool> {
        match &self.data {
            Data::Memory(data) => Ok(f(&data[start as usize..(start + len) as usize])),
            Data::Disk(disk) => {
                let (mut pos, end) = (start, start + len);
                while pos < end {
                    let n = pos / BLOCK as u64;
                    let block = self.block(disk, n)?;
                    let from = (pos - n * BLOCK as u64) as usize;
                    let to = block.len().min(from + (end - pos) as usize);
                    if !f(&block[from..to]) {
                        return Ok(false);
                    }
                    pos += (to - from) as u64;
                }
                Ok(true)
            }
        }
    }

    fn step_slice<T>(self: &Arc<Self>, step: u64, f: impl FnOnce(&[u8]) -> T) -> io::Result<T> {
        let start = step * self.step as u64;
        match &self.data {
            Data::Memory(d) => {
                let start = start as usize;
                Ok(f(&d[start..d.len().min(start + self.step)]))
            }
            Data::Disk(disk) => Ok(f(&self.block(disk, step)?[..])),
        }
    }

    /// Newlines in the first `offset` bytes. `offset` must be indexed.
    pub fn newlines_before(self: &Arc<Self>, offset: u64) -> io::Result<u64> {
        let step = offset / self.step as u64;
        let within = (offset % self.step as u64) as usize;
        let known = {
            let index = self.index.read().unwrap();
            index.before.get(step as usize).copied().unwrap_or(index.newlines)
        };
        if within == 0 {
            return Ok(known);
        }
        Ok(known + self.step_slice(step, |d| count_newlines(&d[..within]))?)
    }

    /// Offset just after newline number `n`, counting from 1.
    pub fn after_newline(self: &Arc<Self>, n: u64) -> io::Result<u64> {
        let (step, skip) = {
            let index = self.index.read().unwrap();
            let step = index.before.partition_point(|c| *c < n) - 1;
            (step as u64, n - index.before[step] - 1)
        };
        self.step_slice(step, |d| memchr::memchr_iter(b'\n', d).nth(skip as usize))?
            .map(|p| step * self.step as u64 + p as u64 + 1)
            .ok_or_else(changed_error)
    }
}
