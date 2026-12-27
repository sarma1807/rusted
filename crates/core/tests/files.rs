//! Opening, saving, backups and recovery on real files.

use editor_core::{
    encoding::Encoding,
    file::{self, Expect, Fingerprint, LoadOptions, Loaded, SaveError},
    settings::Settings,
    store::{self, Dirs, RecoveryInfo, Versioned},
    text::{Edit, Text},
};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// A folder on the project's own disk (XFS here, with snapshots).
fn folder(name: &str) -> PathBuf {
    fresh(Path::new(env!("CARGO_TARGET_TMPDIR")).join(name))
}

/// A folder in memory (tmpfs), which has no snapshots.
fn memory_folder(name: &str) -> PathBuf {
    fresh(PathBuf::from(format!("/dev/shm/editor-core-test-{}-{name}", std::process::id())))
}

fn fresh(p: PathBuf) -> PathBuf {
    if p.exists() {
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o700));
        fs::remove_dir_all(&p).unwrap();
    }
    fs::create_dir_all(&p).unwrap();
    p
}

fn open(path: &Path, dir: &Path, in_memory_max: u64) -> Loaded {
    let o = LoadOptions { in_memory_max, cache_bytes: 1 << 20, encoding: None, temp_dir: dir };
    let mut l = file::load(path, &o).unwrap();
    file::index_all(l.text.original(), || true).unwrap();
    l.text = Text::new(l.text.original().clone(), l.skip).unwrap();
    l
}

fn all(t: &Text) -> Vec<u8> {
    t.read(0..t.len()).unwrap()
}

fn utf8() -> Encoding {
    Encoding::default()
}

fn names(dir: &Path) -> Vec<String> {
    let mut n: Vec<_> =
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    n.sort();
    n
}

fn run(cmd: &str, args: &[&str]) -> String {
    let o = Command::new(cmd).args(args).output().unwrap();
    assert!(o.status.success(), "{cmd}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn saving_through_a_symlink_keeps_links_and_attributes() {
    let d = folder("attributes");
    let real = d.join("real.conf");
    fs::write(&real, "old").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    let path = real.to_str().unwrap();
    run("setfattr", &["-n", "user.note", "-v", "keep me", path]);
    run("setfacl", &["-m", "u:nobody:r", path]);
    let facl = run("getfacl", &["-cp", path]);
    fs::create_dir(d.join("sub")).unwrap();
    let link = d.join("sub/link");
    symlink("../real.conf", &link).unwrap();

    let l = open(&link, &d, 1 << 20);
    let t = l.text.apply(&[Edit::new(0..3, "new")]).unwrap();
    let f = file::save(&t, utf8(), &link, Expect::Unchanged(l.fingerprint), &d).unwrap();

    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read(&real).unwrap(), b"new");
    assert_eq!(run("getfacl", &["-cp", path]), facl);
    assert_eq!(run("getfattr", &["--only-values", "-n", "user.note", path]), "keep me");
    assert_eq!(Fingerprint::read(&real).unwrap(), Some(f));
    assert_eq!(names(&d), ["real.conf", "sub"], "no temporary files may remain");
}

#[test]
fn hard_links_and_locked_folders_are_written_in_place() {
    let d = folder("in-place");
    let private = folder("in-place-private");
    let (a, b) = (d.join("a"), d.join("b"));
    fs::write(&a, "a longer old text").unwrap();
    fs::hard_link(&a, &b).unwrap();
    let inode = fs::metadata(&a).unwrap().ino();
    file::save(&Text::from_bytes("short"), utf8(), &a, Expect::Anything, &private).unwrap();
    assert_eq!(fs::read(&b).unwrap(), b"short");
    assert_eq!(fs::metadata(&a).unwrap().ino(), inode);

    fs::remove_file(&b).unwrap();
    fs::set_permissions(&d, fs::Permissions::from_mode(0o500)).unwrap();
    file::save(&Text::from_bytes("locked folder"), utf8(), &a, Expect::Anything, &private).unwrap();
    fs::set_permissions(&d, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fs::read(&a).unwrap(), b"locked folder");
    assert!(names(&private).is_empty(), "safety copies are removed after success");
}

#[test]
fn write_protected_files_stay_protected() {
    let d = folder("protected");
    let p = d.join("f");
    fs::write(&p, "keep").unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o444)).unwrap();
    let e = file::save(&Text::from_bytes("no"), utf8(), &p, Expect::Anything, &d).unwrap_err();
    assert!(matches!(e, SaveError::Io(e) if e.kind() == std::io::ErrorKind::PermissionDenied));
    assert_eq!(fs::read(&p).unwrap(), b"keep");
}

#[test]
fn changes_by_other_programs_are_never_overwritten() {
    let d = folder("conflict");
    let p = d.join("f");
    fs::write(&p, "one").unwrap();
    let l = open(&p, &d, 1 << 20);
    let expect = Expect::Unchanged(l.fingerprint);
    fs::write(&p, "two").unwrap();
    let save = |expect| file::save(&l.text, utf8(), &p, expect, &d);
    assert!(matches!(save(expect), Err(SaveError::Conflict)));
    assert!(matches!(save(Expect::Missing), Err(SaveError::Conflict)));
    assert_eq!(fs::read(&p).unwrap(), b"two");
    fs::remove_file(&p).unwrap();
    assert!(matches!(save(expect), Err(SaveError::Conflict)), "deleted files count as changed");
    save(Expect::Missing).unwrap();
    assert_eq!(fs::read(&p).unwrap(), b"one");
    assert_eq!(names(&d), ["f"]);
}

/// Another program may write right after our new file appears, while `save`
/// is still finishing. That change must not count as ours.
#[test]
fn changes_right_after_saving_are_noticed() {
    let d = folder("after-saving");
    let path = d.join("a.txt");
    fs::write(&path, "old").unwrap();
    for round in 0..15 {
        let mine = format!("mine {round}");
        let other = {
            let (path, mine) = (path.clone(), mine.clone());
            std::thread::spawn(move || {
                while fs::read(&path).unwrap() != mine.as_bytes() {
                    std::hint::spin_loop();
                }
                fs::write(&path, "from another program").unwrap();
            })
        };
        let ours = file::save(&Text::from_bytes(mine), utf8(), &path, Expect::Anything, &d);
        other.join().unwrap();
        let now = Fingerprint::read(&path).unwrap();
        assert_ne!(now, Some(ours.unwrap()), "round {round}");
    }
}

#[test]
fn unencodable_text_leaves_the_file_alone() {
    let d = folder("unencodable");
    let p = d.join("f");
    fs::write(&p, b"caf\xE9").unwrap();
    let l = open(&p, &d, 1 << 20);
    assert_eq!((l.encoding.name(), all(&l.text)), ("windows-1252", "café".into()));
    let t = l.text.apply(&[Edit::new(0..0, "漢")]).unwrap();
    let e = file::save(&t, l.encoding, &p, Expect::Anything, &d).unwrap_err();
    assert!(matches!(e, SaveError::Unencodable('漢')));
    file::save(&l.text, l.encoding, &p, Expect::Anything, &d).unwrap();
    assert_eq!(fs::read(&p).unwrap(), b"caf\xE9");
}

fn big() -> String {
    (0..200_000).map(|i| format!("line number {i} é\n")).collect()
}

/// Edits and saves a "large" file over itself while others overwrite it.
fn large_file(d: PathBuf, private: PathBuf, hard_link: bool, snapshots: bool) {
    let p = d.join("big.txt");
    let before = big();
    fs::write(&p, &before).unwrap();
    if hard_link {
        fs::hard_link(&p, d.join("other")).unwrap();
    }
    let l = open(&p, &private, 0);
    assert!(l.text.original().is_on_disk());
    assert_eq!(l.text.original().needs_detach(), !snapshots);
    let mut expect = l.fingerprint;
    let mut text = l.text.clone();
    let mut model = before.clone();
    for i in 0..3 {
        // Shift everything, so an in-place save overwrites what it reads.
        text = text.apply(&[Edit::new(0..0, "inserted at the start\n")]).unwrap();
        model.insert_str(0, "inserted at the start\n");
        expect = file::save(&text, utf8(), &p, Expect::Unchanged(expect), &private).unwrap();
        assert!(fs::read_to_string(&p).unwrap() == model, "save {i}");
    }
    assert!(all(&l.text) == before.as_bytes(), "undo to the first version still works");
    if hard_link {
        assert_eq!(fs::metadata(&p).unwrap().nlink(), 2);
    }
    if snapshots {
        fs::write(&p, "overwritten by someone else").unwrap();
        assert!(all(&text) == model.as_bytes());
    }
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn large_file_with_snapshots() {
    large_file(folder("large"), folder("large-private"), false, true);
    large_file(folder("large-link"), folder("large-link-private"), true, true);
}

#[test]
fn large_file_without_snapshots() {
    let private = folder("large-memory-private");
    large_file(memory_folder("large"), private.clone(), false, false);
    large_file(memory_folder("large-link"), private, true, false);
}

#[test]
fn large_utf16_files_are_converted() {
    let d = folder("utf16");
    let p = d.join("f");
    let enc = Encoding::from_name("UTF-16LE").unwrap();
    file::save(&Text::from_bytes(big()), enc, &p, Expect::Missing, &d).unwrap();
    let l = open(&p, &d, 0);
    assert_eq!((l.encoding, l.lossy), (enc, false));
    assert!(all(&l.text) == big().as_bytes());
    let bytes = fs::read(&p).unwrap();
    file::save(&l.text, l.encoding, &p, Expect::Unchanged(l.fingerprint), &d).unwrap();
    assert!(fs::read(&p).unwrap() == bytes);
}

#[test]
fn recovery_restores_edits_and_notices_damage() {
    let d = folder("recovery");
    let (p, r) = (d.join("f"), d.join("r"));
    fs::write(&p, big()).unwrap();
    for complete in [false, true] {
        let l = open(&p, &d, 0);
        let edits = [Edit::new(5..9, "X"), Edit::new(100_000..200_000, "Y".repeat(100_000))];
        let t = l.text.apply(&edits).unwrap();
        let info = RecoveryInfo {
            path: p.clone(),
            fingerprint: Some(l.fingerprint),
            encoding: "UTF-8".into(),
            eol: l.eol,
            complete,
        };
        store::write_recovery(&r, &info, &t).unwrap();
        if !complete {
            assert!(fs::metadata(&r).unwrap().len() < 110_000, "only edits are stored");
        }
        let back = store::read_recovery(&r).unwrap();
        assert_eq!(back.info, info);
        let original = (!complete).then(|| open(&p, &d, 0).text.original().clone());
        assert!(all(&back.into_text(original).unwrap()) == all(&t));

        let mut data = fs::read(&r).unwrap();
        let middle = data.len() / 2;
        data[middle] ^= 1;
        fs::write(&r, &data).unwrap();
        assert!(store::read_recovery(&r).is_err(), "damage");
        fs::write(&r, &data[..middle]).unwrap();
        assert!(store::read_recovery(&r).is_err(), "truncation");
    }
}

fn dirs(name: &str) -> Dirs {
    let d = folder(name);
    Dirs::create(d.join("config"), d.join("data")).unwrap()
}

#[test]
fn settings_survive_upgrades_and_damage() {
    let d = dirs("settings");
    assert_eq!(fs::metadata(&d.data).unwrap().mode() & 0o777, 0o700);
    let mut s = store::load_settings(&d);
    assert_eq!(s.value, Settings::default());
    s.value.autosave_interval_secs = 5;
    s.value.shortcuts.insert("file.save".into(), vec!["F2".into()]);
    s.save().unwrap();
    assert_eq!(store::load_settings(&d).value, s.value);

    fs::write(d.settings(), "format_version = 1\nword_wrap = true\nfuture = 3\n").unwrap();
    let s = store::load_settings(&d);
    assert!(s.value.word_wrap && s.value.autosave_interval_secs == 60 && s.note.is_none());

    let newer = "format_version = 99\nword_wrap = \"soft\"\n";
    fs::write(d.settings(), newer).unwrap();
    let s = store::load_settings(&d);
    assert!(!s.writable && s.note.is_some());
    s.save().unwrap();
    assert_eq!(fs::read_to_string(d.settings()).unwrap(), newer);

    fs::write(d.settings(), "format_version = 1\nword_wrap = = \n").unwrap();
    let s = store::load_settings(&d);
    assert!(s.writable && s.note.is_some());
    s.save().unwrap();
    assert!(names(&d.config).iter().any(|n| n.contains("broken")));

    let old: Versioned<Settings> = Versioned::load(d.settings(), 2);
    assert!(old.note.is_none());
    assert!(names(&d.config).iter().any(|n| n.contains("v1")), "copy before upgrading");
}

#[test]
fn only_one_copy_holds_the_lock() {
    let d = dirs("lock");
    let first = d.lock().unwrap();
    assert!(first.is_some() && d.lock().unwrap().is_none());
    drop(first);
    // Tests running at the same time start processes, which share our open
    // files for a moment and so keep the lock a little longer.
    let free = (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        d.lock().unwrap().is_some()
    });
    assert!(free);
}

#[test]
fn backups_are_kept_within_limits() {
    let d = dirs("backups");
    let p = d.data.join("file.txt");
    fs::write(&p, "x".repeat(1000)).unwrap();
    let kept: Vec<_> = (0..5)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(5));
            store::back_up(&p, &d).unwrap()
        })
        .collect();
    store::prune_backups(&d, Duration::from_secs(60), 2600).unwrap();
    assert!(!kept[2].exists() && kept[3].exists() && kept[4].exists());
    std::thread::sleep(Duration::from_millis(20));
    store::prune_backups(&d, Duration::from_millis(10), u64::MAX).unwrap();
    assert!(names(&d.backups()).is_empty());
}

#[test]
fn autosave_exclusions() {
    let patterns = ["*.conf".into(), "/etc/".into(), " ".into(), "a?c".into()];
    let excluded = |p: &str| store::is_excluded(Path::new(p), &patterns);
    assert!(excluded("/x/nginx.conf") && excluded("/etc/hosts") && excluded("/x/abc"));
    assert!(!excluded("/x/conf") && !excluded("/etcetera/a") && !excluded("/x/ac"));
}

const CHILD: &str = "EDITOR_TEST_CHILD";

fn child(test: &str) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", test, "--ignored", "--nocapture"]);
    c
}

/// Kills a process that keeps saving; the file must always be complete.
#[test]
fn a_crash_while_saving_leaves_a_complete_file() {
    let d = folder("crash");
    let p = d.join("f");
    fs::write(&p, "A".repeat(3 << 20)).unwrap();
    let mut seen = std::collections::HashSet::new();
    // More and longer tries if the computer is too busy to save even once.
    for i in 0..60 {
        if i >= 25 && seen.len() > 1 {
            break;
        }
        let wait = if i < 25 { 40 + i * 7 } else { i * 40 };
        let mut c = child("save_forever")
            .env(CHILD, &p)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(wait));
        c.kill().unwrap();
        c.wait().unwrap();
        let data = fs::read(&p).unwrap();
        assert_eq!(data.len(), 3 << 20);
        assert!(data.iter().all(|b| *b == data[0]), "mixed old and new content");
        seen.insert(data[0]);
    }
    assert!(seen.len() > 1, "the child never saved anything");
}

#[test]
#[ignore = "helper of a_crash_while_saving"]
fn save_forever() {
    let Some(p) = std::env::var_os(CHILD) else { return };
    let p = PathBuf::from(p);
    for i in 0.. {
        let t = Text::from_bytes(vec![b'A' + (i % 26) as u8; 3 << 20]);
        file::save(&t, utf8(), &p, Expect::Anything, p.parent().unwrap()).unwrap();
    }
}

/// Uses a 1 MB disk in a private namespace, so nothing else is affected.
#[test]
fn a_full_disk_keeps_the_old_file() {
    let d = folder("full");
    let exe = std::env::current_exe().unwrap();
    let script = format!(
        "mount -t tmpfs -o size=1m none '{0}' && {1} '{2}' --exact full_disk --ignored --nocapture",
        d.display(),
        format_args!("{CHILD}='{}'", d.display()),
        exe.display()
    );
    let o = Command::new("unshare").args(["-rm", "sh", "-c", &script]).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success() && out.contains("full disk checked"), "{out}\n{o:?}");
}

#[test]
#[ignore = "helper of a_full_disk"]
fn full_disk() {
    let Some(d) = std::env::var_os(CHILD) else { return };
    let d = PathBuf::from(d);
    let (a, b) = (d.join("a"), d.join("b"));
    let private = d.join("private");
    fs::create_dir(&private).unwrap();
    fs::write(&a, "old text").unwrap();
    fs::write(&b, "old text").unwrap();
    fs::hard_link(&b, d.join("c")).unwrap();
    let t = Text::from_bytes("x".repeat(2 << 20));
    for p in [&a, &b] {
        let e = file::save(&t, utf8(), p, Expect::Anything, &private).unwrap_err();
        assert!(matches!(e, SaveError::Io(_)), "{e:?}");
        assert_eq!(fs::read(p).unwrap(), b"old text");
    }
    assert_eq!(names(&d), ["a", "b", "c", "private"]);
    println!("full disk checked");
}
