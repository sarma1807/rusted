//! Everything the app keeps between runs: settings, session, unsaved files,
//! backups and recovery files.

use crate::{
    document::Eol,
    encoding::Encoding,
    file::{self, Fingerprint},
    original::{Original, hash},
    settings::{self, Settings},
    text::{Part, Text},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, DirBuilder, File},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

pub const SESSION_VERSION: u32 = 1;

/// Private folders of the app.
#[derive(Clone, Debug)]
pub struct Dirs {
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Dirs {
    /// Creates the folders, readable only by the user.
    pub fn create(config: PathBuf, data: PathBuf) -> io::Result<Self> {
        let d = Self { config, data };
        for p in [&d.config, &d.data, &d.unsaved(), &d.backups(), &d.recovery()] {
            DirBuilder::new().recursive(true).mode(0o700).create(p)?;
        }
        Ok(d)
    }

    pub fn unsaved(&self) -> PathBuf {
        self.data.join("unsaved")
    }

    pub fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }

    pub fn recovery(&self) -> PathBuf {
        self.data.join("recovery")
    }

    pub fn settings(&self) -> PathBuf {
        self.config.join("settings.toml")
    }

    pub fn session(&self) -> PathBuf {
        self.data.join("session.toml")
    }

    /// Held while the app runs, so a second copy cannot touch our files.
    pub fn lock(&self) -> io::Result<Option<File>> {
        let f = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.data.join("lock"))?;
        match f.try_lock() {
            Ok(()) => Ok(Some(f)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    pub fn new_recovery(&self) -> PathBuf {
        self.recovery().join(format!("{}.recovery", file::unique()))
    }

    /// Path for the next new document: "new 1", "new 2" and so on.
    pub fn next_unsaved(&self, taken: &[PathBuf]) -> PathBuf {
        (1..)
            .map(|n| self.unsaved().join(format!("new {n}")))
            .find(|p| !p.exists() && !taken.contains(p))
            .unwrap()
    }
}

/// A file with a format version. Files from a newer release are never
/// overwritten; broken or older ones are copied before they are replaced.
#[derive(Debug)]
pub struct Versioned<T> {
    pub value: T,
    path: PathBuf,
    version: u32,
    pub writable: bool,
    /// Something the user should know about.
    pub note: Option<String>,
}

impl<T: Serialize + DeserializeOwned + Default> Versioned<T> {
    pub fn load(path: PathBuf, version: u32) -> Self {
        let mut this = Self { value: T::default(), path, version, writable: true, note: None };
        let name = this.path.file_name().unwrap().to_string_lossy().into_owned();
        let text = match fs::read_to_string(&this.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return this,
            Err(e) => {
                this.writable = false;
                this.note = Some(format!("{name} could not be read: {e}"));
                return this;
            }
        };
        let table = text.parse::<toml::Table>();
        let found = table
            .as_ref()
            .ok()
            .and_then(|t| t.get("format_version"))
            .and_then(toml::Value::as_integer);
        if found.is_some_and(|f| f > i64::from(version)) {
            this.writable = false;
            this.note = Some(format!(
                "{name} is from a newer version of this app. It is left untouched and defaults \
                 are used."
            ));
            return this;
        }
        if found.is_some_and(|f| f < i64::from(version)) {
            this.keep_copy(&format!("v{}", found.unwrap()));
        }
        // Migrations from older versions go here once there are any.
        match table
            .map_err(|e| e.to_string())
            .and_then(|t| t.try_into::<T>().map_err(|e| e.to_string()))
        {
            Ok(v) => this.value = v,
            Err(_) => {
                let copy = this.keep_copy("broken");
                this.note = Some(format!("{name} was damaged. A copy is in {}.", copy.display()));
            }
        }
        this
    }

    fn keep_copy(&self, tag: &str) -> PathBuf {
        let to = self.path.with_extension(format!("{tag}-{}.toml", file::unique()));
        let _ = file::copy_private(&self.path, &to);
        to
    }

    pub fn save(&self) -> io::Result<()> {
        if !self.writable {
            return Ok(());
        }
        let body = toml::to_string(&self.value).map_err(io::Error::other)?;
        let text = format!("format_version = {}\n{body}", self.version);
        file::write_private(&self.path, text.as_bytes())
    }
}

pub fn load_settings(dirs: &Dirs) -> Versioned<Settings> {
    Versioned::load(dirs.settings(), settings::FORMAT_VERSION)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub active: usize,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    /// Split view: places in `tabs` from left to right. Empty if it is off.
    pub columns: Vec<usize>,
    pub recent: Vec<PathBuf>,
    pub tabs: Vec<TabState>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabState {
    pub path: PathBuf,
    /// The path is in our own folder; the user has not chosen a place yet.
    pub unsaved: bool,
    /// Holds changes that are not in the file itself.
    pub recovery: Option<PathBuf>,
    pub encoding: Option<String>,
    pub language: Option<String>,
    pub caret: u64,
    pub top_line: u64,
}

pub fn load_session(dirs: &Dirs) -> Versioned<Session> {
    Versioned::load(dirs.session(), SESSION_VERSION)
}

/// Copies `path` before the first auto-save changes it.
pub fn back_up(path: &Path, dirs: &Dirs) -> io::Result<PathBuf> {
    let name: String =
        path.file_name().unwrap_or_default().to_string_lossy().chars().take(60).collect();
    let to = dirs.backups().join(format!("{}-{name}", file::unique()));
    file::copy_private(path, &to)?;
    // Lets the user find out where a backup came from.
    file::write_private(&to.with_added_extension("origin"), path.as_os_str().as_encoded_bytes())?;
    Ok(to)
}

/// Deletes backups that are too old, then the oldest beyond the size limit.
pub fn prune_backups(dirs: &Dirs, keep: Duration, max_bytes: u64) -> io::Result<()> {
    let mut all = vec![];
    for entry in fs::read_dir(dirs.backups())? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_file() {
            all.push((meta.modified()?, meta.len(), entry.path()));
        }
    }
    all.sort_by_key(|f| std::cmp::Reverse(f.0));
    let (now, mut total) = (SystemTime::now(), 0);
    for (time, size, path) in all {
        total += size;
        let old = now.duration_since(time).is_ok_and(|age| age > keep);
        if old || total > max_bytes {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Describes the document a recovery file belongs to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecoveryInfo {
    pub path: PathBuf,
    pub fingerprint: Option<Fingerprint>,
    pub encoding: String,
    pub eol: Eol,
    /// The file holds the whole text, not just the changes.
    pub complete: bool,
}

const MAGIC: &[u8; 8] = b"EDITREC1";

/// Saves the text, or for large files only its difference from the original.
pub fn write_recovery(path: &Path, info: &RecoveryInfo, text: &Text) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    let file = File::options().write(true).create(true).truncate(true).mode(0o600).open(&temp)?;
    let mut out = Hashed { out: io::BufWriter::new(file), block: vec![], hash: 0 };
    let head = toml::to_string(info).map_err(io::Error::other)?;
    out.put(MAGIC)?;
    out.put(&(head.len() as u64).to_le_bytes())?;
    out.put(head.as_bytes())?;
    if info.complete {
        out.put(&[1])?;
        out.put(&text.len().to_le_bytes())?;
        let mut result = Ok(());
        text.slices(0..text.len(), &mut |s| {
            result = out.put(s);
            result.is_ok()
        })?;
        result?;
    } else {
        text.parts(&mut |part| match part {
            Part::Original(r) => {
                out.put(&[0])?;
                out.put(&r.start.to_le_bytes())?;
                out.put(&r.end.to_le_bytes())
            }
            Part::Added(data) => {
                out.put(&[1])?;
                out.put(&(data.len() as u64).to_le_bytes())?;
                out.put(data)
            }
        })?;
    }
    out.put(&[2])?;
    let sum = add_hash(out.hash, &out.block);
    out.out.write_all(&sum.to_le_bytes())?;
    out.out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    fs::rename(temp, path)
}

/// Hashes the file in fixed blocks, however it is written.
struct Hashed {
    out: io::BufWriter<File>,
    block: Vec<u8>,
    hash: u64,
}

const HASH_BLOCK: usize = 64 * 1024;

fn add_hash(sum: u64, block: &[u8]) -> u64 {
    sum.rotate_left(7) ^ hash(block)
}

impl Hashed {
    fn put(&mut self, data: &[u8]) -> io::Result<()> {
        let mut rest = data;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(HASH_BLOCK - self.block.len()));
            self.block.extend_from_slice(now);
            if self.block.len() == HASH_BLOCK {
                self.hash = add_hash(self.hash, &self.block);
                self.block.clear();
            }
            rest = later;
        }
        self.out.write_all(data)
    }
}

pub struct Recovery {
    pub info: RecoveryInfo,
    parts: Vec<Stored>,
}

enum Stored {
    Original(std::ops::Range<u64>),
    Added(Vec<u8>),
}

pub fn read_recovery(path: &Path) -> io::Result<Recovery> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "the recovery file is damaged");
    let data = fs::read(path)?;
    let (body, sum) = data.split_last_chunk::<8>().ok_or_else(bad)?;
    // Written blocks end with a possibly empty one.
    let blocks = body.chunks_exact(HASH_BLOCK);
    let end = add_hash(0, blocks.remainder());
    let hashed = blocks.fold(0, add_hash).rotate_left(7) ^ end;
    if hashed != u64::from_le_bytes(*sum) {
        return Err(bad());
    }
    let mut rest = body;
    let mut take = |n: u64| -> io::Result<&[u8]> {
        if n > rest.len() as u64 {
            return Err(bad());
        }
        let (a, b) = rest.split_at(n as usize);
        rest = b;
        Ok(a)
    };
    let number = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    if take(8)? != MAGIC {
        return Err(bad());
    }
    let head = number(take(8)?);
    let head = std::str::from_utf8(take(head)?).map_err(|_| bad())?;
    let info: RecoveryInfo = toml::from_str(head).map_err(|_| bad())?;
    let mut parts = vec![];
    loop {
        match take(1)?[0] {
            0 => {
                let start = number(take(8)?);
                parts.push(Stored::Original(start..number(take(8)?)));
            }
            1 => {
                let len = number(take(8)?);
                parts.push(Stored::Added(take(len)?.to_vec()));
            }
            2 => break,
            _ => return Err(bad()),
        }
    }
    Ok(Recovery { info, parts })
}

impl Recovery {
    /// Rebuilds the text. `original` is needed unless the file is complete.
    pub fn into_text(self, original: Option<Arc<Original>>) -> io::Result<Text> {
        if self.info.complete {
            let mut all = vec![];
            for p in self.parts {
                if let Stored::Added(d) = p {
                    all.extend(d);
                }
            }
            return Ok(Text::from_bytes(all));
        }
        let original = original.ok_or_else(|| io::Error::other("the original file is missing"))?;
        Text::from_parts(
            original,
            self.parts.iter().map(|p| match p {
                Stored::Original(r) => Part::Original(r.clone()),
                Stored::Added(d) => Part::Added(d),
            }),
        )
    }

    pub fn encoding(&self) -> Encoding {
        Encoding::from_name(&self.info.encoding).unwrap_or_default()
    }
}

/// True if auto-save must leave this file alone.
pub fn is_excluded(path: &Path, patterns: &[String]) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    patterns.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).any(|p| {
        if p.contains('/') {
            let folder = match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
                (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
                _ => PathBuf::from(p),
            };
            path.starts_with(folder)
        } else {
            wildcard(p.as_bytes(), name.as_bytes())
        }
    })
}

/// Matches `*` and `?`.
pub fn wildcard(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n, mut star) = (0, 0, None);
    while n < name.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, n));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((sp, sn)) = star {
            star = Some((sp, sn + 1));
            p = sp + 1;
            n = sn + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == b'*')
}
