//! Opening files, and saving them without ever leaving a damaged file behind.

use crate::{
    document::Eol,
    encoding::{self, EncodeError, Encoding},
    original::{BLOCK, Original},
    text::Text,
};
use rustix::fs::{self as rfs, AtFlags, Gid, Mode, OFlags, Uid, XattrFlags};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::Arc,
};

/// Identifies the state of a file, to notice changes by other programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fingerprint {
    pub device: u64,
    pub inode: u64,
    pub size: u64,
    pub seconds: i64,
    pub nanos: i64,
}

impl Fingerprint {
    pub fn of(m: &fs::Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            size: m.size(),
            seconds: m.mtime(),
            nanos: m.mtime_nsec(),
        }
    }

    /// None if the file does not exist.
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match fs::metadata(path) {
            Ok(m) => Ok(Some(Self::of(&m))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

pub struct LoadOptions<'a> {
    pub in_memory_max: u64,
    pub cache_bytes: u64,
    /// None to detect it.
    pub encoding: Option<Encoding>,
    /// Private folder for converted copies of large files.
    pub temp_dir: &'a Path,
}

pub struct Loaded {
    /// For large files this is only the start; see [`Original::index_next`].
    pub text: Text,
    /// Bytes at the start of the original that are not text.
    pub skip: u64,
    pub encoding: Encoding,
    pub eol: Eol,
    pub fingerprint: Fingerprint,
    /// Some bytes were not valid in the encoding; saving would lose them.
    pub lossy: bool,
    pub writable: bool,
}

/// A file without a name that disappears when closed.
pub fn unnamed_file(dir: &Path) -> io::Result<File> {
    let flags = OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC;
    Ok(rfs::open(dir, flags, Mode::RUSR | Mode::WUSR)?.into())
}

fn snapshot(file: &File, path: &Path) -> io::Result<File> {
    let copy = unnamed_file(path.parent().unwrap_or(Path::new("/")))?;
    rfs::ioctl_ficlone(&copy, file)?;
    Ok(copy)
}

pub fn is_writable(path: &Path) -> bool {
    rfs::access(path, rfs::Access::WRITE_OK).is_ok()
}

pub fn load(path: &Path, opts: &LoadOptions) -> io::Result<Loaded> {
    let path = path.canonicalize()?;
    let mut file = File::open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
    }
    let writable = is_writable(&path);
    if meta.size() <= opts.in_memory_max {
        // Read again if the file changes meanwhile.
        for _ in 0..5 {
            let before = Fingerprint::of(&file.metadata()?);
            let mut data = Vec::with_capacity(before.size as usize + 1);
            file.read_to_end(&mut data)?;
            if Fingerprint::read(&path)? == Some(before) {
                return from_memory(data, opts, before, writable);
            }
            file = File::open(&path)?;
        }
        return Err(io::Error::other("the file keeps changing"));
    }

    let fingerprint = Fingerprint::of(&meta);
    let (file, private) = match snapshot(&file, &path) {
        Ok(s) => (s, true),
        Err(_) => (file, false),
    };
    let len = file.metadata()?.size();
    let mut sample = vec![0; 1 << 20];
    let n = std::os::unix::fs::FileExt::read_at(&file, &mut sample, 0)?;
    sample.truncate(n);
    let enc = opts.encoding.unwrap_or_else(|| Encoding::detect(&sample, false));
    let (original, skip, lossy) = if enc.is_utf8() {
        let bom = sample.starts_with(b"\xEF\xBB\xBF");
        let original = Original::from_file(file, len, private, opts.cache_bytes);
        (original, if bom { 3 } else { 0 }, false)
    } else {
        let mut converted = unnamed_file(opts.temp_dir)?;
        let mut out = BufWriter::new(&mut converted);
        let lossy = encoding::decode(enc, &mut &file, &mut out)?;
        out.flush()?;
        drop(out);
        let len = converted.metadata()?.size();
        (Original::from_file(converted, len, true, opts.cache_bytes), 0, lossy)
    };
    original.index_next()?;
    let text = Text::new(original, skip)?;
    let eol = Eol::detect(&text.read(0..BLOCK as u64)?);
    let encoding = Encoding { bom: enc.bom || skip > 0, ..enc };
    Ok(Loaded { text, skip, encoding, eol, fingerprint, lossy, writable })
}

fn from_memory(
    data: Vec<u8>,
    opts: &LoadOptions,
    fingerprint: Fingerprint,
    writable: bool,
) -> io::Result<Loaded> {
    let mut encoding = opts.encoding.unwrap_or_else(|| Encoding::detect(&data, true));
    let (mut lossy, mut skip) = (false, 0);
    let utf8 = if encoding.is_utf8() {
        encoding.bom = data.starts_with(b"\xEF\xBB\xBF");
        skip = encoding.bom_len();
        data
    } else {
        let marked = match encoding.name() {
            "UTF-16LE" => data.starts_with(b"\xFF\xFE"),
            "UTF-16BE" => data.starts_with(b"\xFE\xFF"),
            _ => false,
        };
        encoding.bom = marked;
        let mut out = Vec::with_capacity(data.len() * 2);
        lossy = encoding::decode(encoding, &mut &data[..], &mut out)?;
        out.shrink_to_fit();
        out
    };
    let eol = Eol::detect(&utf8[..utf8.len().min(BLOCK)]);
    let text = Text::new(Original::from_memory(utf8), skip)?;
    Ok(Loaded { text, skip, encoding, eol, fingerprint, lossy, writable })
}

#[derive(Debug)]
pub enum SaveError {
    /// Another program changed, replaced or deleted the file.
    Conflict,
    /// The encoding lacks this character.
    Unencodable(char),
    /// Writing failed half-way; the complete text is in this file.
    Interrupted {
        copy: PathBuf,
        error: io::Error,
    },
    Io(io::Error),
}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<rustix::io::Errno> for SaveError {
    fn from(e: rustix::io::Errno) -> Self {
        Self::Io(e.into())
    }
}

impl From<EncodeError> for SaveError {
    fn from(e: EncodeError) -> Self {
        match e {
            EncodeError::Unencodable(c) => Self::Unencodable(c),
            EncodeError::Io(e) => Self::Io(e),
        }
    }
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Conflict => write!(f, "The file was changed by another program."),
            Self::Unencodable('\u{FFFD}') => {
                write!(f, "The text contains bytes that this encoding cannot store.")
            }
            Self::Unencodable(c) => write!(f, "The encoding cannot store the character “{c}”."),
            Self::Interrupted { copy, error } => {
                write!(f, "Saving failed ({error}). The full text is in {}.", copy.display())
            }
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// What the file on disk must look like for saving to go ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    /// The file as last loaded or saved.
    Unchanged(Fingerprint),
    /// There must be no file yet.
    Missing,
    /// The user has agreed to overwrite whatever is there.
    Anything,
}

impl Expect {
    fn check(self, path: &Path) -> Result<(), SaveError> {
        let ok = match self {
            Self::Unchanged(f) => Fingerprint::read(path)? == Some(f),
            Self::Missing => Fingerprint::read(path)?.is_none(),
            Self::Anything => true,
        };
        if ok { Ok(()) } else { Err(SaveError::Conflict) }
    }
}

/// Follows symlinks, including one that points to a file not yet created.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..40 {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let parent = parent.canonicalize()?;
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        path = parent.join(name);
        match fs::read_link(&path) {
            Ok(target) => path = parent.join(target),
            Err(_) => return Ok(path),
        }
    }
    Err(io::Error::other("too many symbolic links"))
}

/// Writes `text` to `path` and returns the new fingerprint. `private_dir`
/// holds safety copies while a file has to be rewritten in place.
pub fn save(
    text: &Text,
    enc: Encoding,
    path: &Path,
    expect: Expect,
    private_dir: &Path,
) -> Result<Fingerprint, SaveError> {
    let path = resolve(path)?;
    expect.check(&path)?;
    let old = match fs::metadata(&path) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(m) = &old {
        if !m.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file").into());
        }
        // A rename would silently get around write protection.
        rfs::access(&path, rfs::Access::WRITE_OK)?;
        if m.nlink() > 1 {
            return save_in_place(text, enc, &path, expect, private_dir);
        }
    }
    let dir = path.parent().unwrap();
    let mut temp = match TempFile::create(dir, path.file_name().unwrap(), old.is_some()) {
        Ok(t) => t,
        Err(_) if old.is_some() => {
            return save_in_place(text, enc, &path, expect, private_dir);
        }
        Err(e) => return Err(e.into()),
    };
    write_all(text, enc, &temp.file)?;
    if let Some(m) = &old
        && copy_attributes(&File::open(&path)?, m, &temp.file).is_err()
    {
        drop(temp);
        return save_in_place(text, enc, &path, expect, private_dir);
    }
    temp.file.sync_all()?;
    temp.give_name()?;
    // Taken before others can reach the file: whatever they write from the
    // moment it appears must count as a change.
    let fingerprint = Fingerprint::of(&temp.file.metadata()?);
    expect.check(&path)?;
    if expect == Expect::Missing {
        // Fails instead of replacing a file created in the last moment.
        rfs::renameat_with(
            rfs::CWD,
            temp.path.as_ref().unwrap(),
            rfs::CWD,
            &path,
            rfs::RenameFlags::NOREPLACE,
        )
        .or_else(|e| match e {
            rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS => {
                rfs::rename(temp.path.as_ref().unwrap(), &path)
            }
            e => Err(e),
        })
        .map_err(|e| if e == rustix::io::Errno::EXIST { SaveError::Conflict } else { e.into() })?;
    } else {
        fs::rename(temp.path.as_ref().unwrap(), &path)?;
    }
    temp.path = None;
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(fingerprint)
}

fn write_all(text: &Text, enc: Encoding, file: &File) -> Result<(), SaveError> {
    let mut out = BufWriter::with_capacity(256 * 1024, file);
    encoding::encode(text, enc, &mut out)?;
    out.flush()?;
    Ok(())
}

/// Used when replacing the file would break hard links or change its owner.
fn save_in_place(
    text: &Text,
    enc: Encoding,
    path: &Path,
    expect: Expect,
    private_dir: &Path,
) -> Result<Fingerprint, SaveError> {
    // Parts of the text may still be read from the file being overwritten.
    if text.original().needs_detach() {
        text.original().detach(unnamed_file(private_dir)?)?;
    }
    let name = path.file_name().unwrap().to_string_lossy();
    let copy_path = private_dir.join(format!("{}-{name}", unique()));
    let mut copy =
        File::options().read(true).write(true).create_new(true).mode(0o600).open(&copy_path)?;
    let prepared = write_all(text, enc, &copy)
        .and_then(|()| Ok(copy.sync_all()?))
        .and_then(|()| expect.check(path));
    if let Err(e) = prepared {
        let _ = fs::remove_file(&copy_path);
        return Err(e);
    }
    let mut overwrite = || -> io::Result<Fingerprint> {
        io::Seek::rewind(&mut copy)?;
        let mut out = File::options().write(true).open(path)?;
        let size = io::copy(&mut copy, &mut out)?;
        out.set_len(size)?;
        // Before the slow part, so that changes made meanwhile are noticed.
        let fingerprint = Fingerprint::of(&out.metadata()?);
        out.sync_all()?;
        Ok(fingerprint)
    };
    match overwrite() {
        Ok(f) => {
            let _ = fs::remove_file(&copy_path);
            Ok(f)
        }
        Err(error) => Err(SaveError::Interrupted { copy: copy_path, error }),
    }
}

/// Gives `to` the owner, permissions, ACLs and labels of `from`.
fn copy_attributes(from: &File, m: &fs::Metadata, to: &File) -> io::Result<()> {
    let new = to.metadata()?;
    if (new.uid(), new.gid()) != (m.uid(), m.gid()) {
        rfs::fchown(to, Some(Uid::from_raw(m.uid())), Some(Gid::from_raw(m.gid())))?;
    }
    to.set_permissions(fs::Permissions::from_mode(m.mode() & 0o7777))?;
    let mut names = vec![0u8; 64 * 1024];
    let n = match rfs::flistxattr(from, &mut names[..]) {
        Ok(n) => n,
        Err(rustix::io::Errno::OPNOTSUPP) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let read = |f: &File, name: &[u8]| -> rustix::io::Result<Vec<u8>> {
        let mut value = vec![0u8; 64 * 1024];
        let n = rfs::fgetxattr(f, name, &mut value[..])?;
        value.truncate(n);
        Ok(value)
    };
    for name in names[..n].split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let value = read(from, name)?;
        if read(to, name).ok().as_ref() != Some(&value) {
            rfs::fsetxattr(to, name, &value, XattrFlags::empty())?;
        }
    }
    Ok(())
}

pub(crate) fn unique() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}-{n:x}", now.as_nanos(), std::process::id())
}

/// Stays nameless until just before the rename where the file system allows
/// it, so that a crash leaves nothing behind.
struct TempFile {
    file: File,
    path: Option<PathBuf>,
    name: PathBuf,
}

impl TempFile {
    fn create(dir: &Path, name: &OsStr, private: bool) -> io::Result<Self> {
        // Longest allowed name is 255 bytes; the original may already be long.
        let short: String = name.to_string_lossy().chars().take(40).collect();
        let name = dir.join(format!(".{short}.{}.tmp", unique()));
        let mode = if private { 0o600 } else { 0o666 };
        let flags = OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC;
        if Path::new("/proc/self/fd").exists()
            && let Ok(fd) = rfs::open(dir, flags, Mode::from_raw_mode(mode))
        {
            return Ok(Self { file: fd.into(), path: None, name });
        }
        let file =
            File::options().read(true).write(true).create_new(true).mode(mode).open(&name)?;
        Ok(Self { file, path: Some(name.clone()), name })
    }

    fn give_name(&mut self) -> io::Result<()> {
        if self.path.is_none() {
            let fd = format!("/proc/self/fd/{}", self.file.as_fd().as_raw_fd());
            rfs::linkat(rfs::CWD, fd, rfs::CWD, &self.name, AtFlags::SYMLINK_FOLLOW)?;
            self.path = Some(self.name.clone());
        }
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(p) = &self.path {
            let _ = fs::remove_file(p);
        }
    }
}

/// Atomically writes a small private file, such as settings.
pub fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let temp = path.with_file_name(format!(".{}.tmp", unique()));
    let mut f = File::options().write(true).create_new(true).mode(0o600).open(&temp)?;
    let result =
        f.write_all(data).and_then(|()| f.sync_all()).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Copies a file as cheaply as the file system allows.
pub fn copy_private(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let mut target = File::options().write(true).create_new(true).mode(0o600).open(to)?;
    if rfs::ioctl_ficlone(&target, &source).is_err() {
        io::copy(&mut source, &mut target)?;
    }
    Ok(())
}

/// Indexes the rest of a large file; `progress` returns false to stop.
pub fn index_all(original: &Arc<Original>, mut progress: impl FnMut() -> bool) -> io::Result<()> {
    while original.index_next()? {
        if !progress() {
            break;
        }
    }
    Ok(())
}
