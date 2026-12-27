//! Validates app.properties and compiles its values into the executable.
//! Set APP_PROPERTIES to an absolute path to use a different file.

use std::{collections::HashMap, env, fs, path::PathBuf, process::exit};

type Check = fn(&str) -> bool;

const KEYS: [(&str, Check, &str); 7] = [
    (
        "APP_COMPILE_NAME",
        compile_name,
        "lowercase letters, digits and hyphens, starting with a letter",
    ),
    ("APP_DISPLAY_NAME", display_name, "1 to 60 printable characters"),
    ("APP_VERSION", version, "MAJOR.MINOR.PATCH, for example 0.1.0"),
    ("APP_VERSION_DATE", date, "a real date as DD-MON-YYYY, for example 23-DEC-2026"),
    ("APP_AUTHOR", display_name, "1 to 60 printable characters"),
    ("APP_URL", url, "a web address without spaces, such as www.example.org/app"),
    ("APP_ID", app_id, "a reverse-domain name such as io.github.name.App"),
];

fn compile_name(v: &str) -> bool {
    v.len() <= 60
        && v.starts_with(|c: char| c.is_ascii_lowercase())
        && v.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn display_name(v: &str) -> bool {
    (1..=60).contains(&v.chars().count()) && !v.chars().any(char::is_control)
}

fn url(v: &str) -> bool {
    (1..=100).contains(&v.len()) && v.contains('.') && v.chars().all(|c| c.is_ascii_graphic())
}

fn number(v: &str) -> Option<u32> {
    let canonical = v == "0" || !v.starts_with('0');
    (canonical && v.chars().all(|c| c.is_ascii_digit())).then(|| v.parse().ok())?
}

fn version(v: &str) -> bool {
    let parts: Vec<_> = v.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| number(p).is_some())
}

fn date(v: &str) -> bool {
    let parts: Vec<_> = v.split('-').collect();
    let [day, month, year] = parts[..] else { return false };
    let digits = |s: &str, len| s.len() == len && s.bytes().all(|c| c.is_ascii_digit());
    if !digits(day, 2) || !digits(year, 4) {
        return false;
    }
    let (d, y): (u32, u32) = (day.parse().unwrap(), year.parse().unwrap());
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match month {
        "JAN" | "MAR" | "MAY" | "JUL" | "AUG" | "OCT" | "DEC" => 31,
        "APR" | "JUN" | "SEP" | "NOV" => 30,
        "FEB" if leap => 29,
        "FEB" => 28,
        _ => 0,
    };
    (1..=days).contains(&d)
}

fn app_id(v: &str) -> bool {
    v.len() <= 255
        && v.split('.').count() >= 2
        && v.split('.').all(|p| {
            p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

fn fail(msg: &str) -> ! {
    eprintln!("app.properties error: {msg}");
    exit(1)
}

fn main() {
    println!("cargo::rerun-if-env-changed=APP_PROPERTIES");
    let path = env::var_os("APP_PROPERTIES").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../app.properties")
    });
    println!("cargo::rerun-if-changed={}", path.display());

    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| fail(&format!("cannot read {}: {e}", path.display())));
    let mut values = HashMap::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let n = i + 1;
        let Some((key, value)) = line.split_once('=') else {
            fail(&format!("line {n}: expected KEY=value"))
        };
        let key = key.trim();
        if !KEYS.iter().any(|k| k.0 == key) {
            fail(&format!("line {n}: unknown key {key}"));
        }
        if values.insert(key, value.trim()).is_some() {
            fail(&format!("line {n}: {key} is set twice"));
        }
    }
    for (key, valid, expected) in KEYS {
        match values.get(key) {
            None => fail(&format!("{key} is missing (expected {expected})")),
            Some(v) if !valid(v) => fail(&format!("{key}={v} is invalid (expected {expected})")),
            Some(v) => println!("cargo::rustc-env={key}={v}"),
        }
    }
}
