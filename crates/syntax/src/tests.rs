use super::*;
use Style::*;

/// The style of the first occurrence of `needle`.
fn style(language: &str, text: &str, needle: &str) -> Style {
    let mut lexer = Lexer::new(by_id(language).unwrap().grammar());
    let place = text.find(needle).unwrap_or_else(|| panic!("{needle:?} is not in the sample"));
    let (mut state, mut start, mut tokens) = (START, 0, vec![]);
    for line in text.split('\n') {
        state = lexer.line(state, line.as_bytes(), &mut tokens);
        assert_eq!(tokens.last().map_or(0, |t| t.end as usize), line.len(), "{language}: {line}");
        if place < start + line.len() {
            let at = |p: usize| {
                tokens.iter().find(|t| t.end as usize > p - start).map_or(Text, |t| t.style)
            };
            let first = at(place);
            for p in place..place + needle.len() {
                assert_eq!(at(p), first, "{language}: {needle:?} has several styles: {tokens:?}");
            }
            return first;
        }
        start += line.len() + 1;
    }
    unreachable!()
}

fn check(language: &str, text: &str, expected: &[(&str, Style)]) {
    for (needle, s) in expected {
        assert_eq!(style(language, text, needle), *s, "{language}: {needle:?}");
    }
}

#[test]
fn all_languages_compile() {
    for l in all() {
        assert!(!l.name().is_empty());
        let mut lexer = Lexer::new(l.grammar());
        let mut out = vec![];
        assert_eq!(lexer.line(START, b"", &mut out), START, "{}", l.id);
    }
}

#[test]
fn c_family() {
    check(
        "c",
        "#include <stdio.h> // why\n#define TWICE(x) \\\n  more\nint main(void) { /* a\nb */ \
         return printf(\"n %5d\\n\", 0x1F); }\nchar c = '\\n'; struct S *p;",
        &[
            ("#include", Preprocessor),
            ("<stdio.h>", String),
            ("// why", Comment),
            ("more", Preprocessor),
            ("int", Type),
            ("main", Function),
            ("b */", Comment),
            ("return", Keyword),
            ("printf", Function),
            ("%5d", Escape),
            ("\\n\"".trim_end_matches('"'), Escape),
            ("0x1F", Number),
            ("'\\n'", String),
            ("struct", Keyword),
        ],
    );
    check(
        "cpp",
        "auto s = R\"x(one )\" \n two)x\"; class Foo : public Bar {};\nif (a) std::string t;",
        &[
            ("one )\"", String),
            (" two)x\"", String),
            ("class", Keyword),
            ("public", Keyword),
            ("if", Keyword),
            ("string", Type),
        ],
    );
    check(
        "java",
        "@Override public String get(int i) { return \"a\\tb\" + MAX; } /** @param x */\n\"\"\"\nraw\n\"\"\";",
        &[
            ("@Override", Preprocessor),
            ("String", Type),
            ("get", Function),
            ("\\t", Escape),
            ("MAX", Constant),
            ("@param", Keyword),
            ("raw", String),
        ],
    );
    check(
        "go",
        "func Add(a int) (r error) { x := `raw\nmore`; return nil } // end\ntype T struct{}",
        &[
            ("func", Keyword),
            ("Add", Function),
            ("int", Type),
            ("more`", String),
            ("nil", Constant),
            ("// end", Comment),
            ("T", Type),
        ],
    );
}

#[test]
fn rust() {
    check(
        "rust",
        "#[derive(Debug)]\nfn run<'a>(x: &'a str) -> Option<u8> {\n let c = 'x'; let r = r#\"a \"b\n\
         c\"#; println!(\"v {x:?} \\n\", 1_000u64);\n /* a /* b */ still */ self.go();\n}",
        &[
            ("#[derive(Debug)]", Preprocessor),
            ("fn", Keyword),
            ("run", Function),
            ("'a", Attribute),
            ("str", Type),
            ("Option", Type),
            ("'x'", String),
            ("a \"b", String),
            ("c\"#", String),
            ("println!", Function),
            ("{x:?}", Escape),
            ("1_000u64", Number),
            ("still", Comment),
            ("self", Keyword),
            ("go", Function),
        ],
    );
}

#[test]
fn python() {
    check(
        "python",
        "@cached\ndef go(self, n=0x1f):\n    '''doc\n    more'''\n    s = f\"a {n + 2} {{b\" # end\n    \
         return None if n in (1,) else r'\\d'\nclass Foo(Exception): pass",
        &[
            ("@cached", Preprocessor),
            ("def", Keyword),
            ("go", Function),
            ("self", Attribute),
            ("0x1f", Number),
            ("more'''", String),
            ("2", Number),
            ("{{", Escape),
            ("b\"", String),
            ("# end", Comment),
            ("None", Constant),
            ("r'\\d'", String),
            ("Foo", Type),
            ("Exception", Type),
        ],
    );
}

#[test]
fn javascript_and_typescript() {
    check(
        "javascript",
        "const re = /a[/]b\\/c/gi, d = 4 / 2 / 1;\nlet t = `x ${ f({a: 'q'}) + 7 } y\nz`; \
         async function load() { return null } // c",
        &[
            ("const", Keyword),
            ("/a[/]b\\/c/gi", Escape),
            ("2", Number),
            ("'q'", String),
            ("7", Number),
            (" y", String),
            ("z`", String),
            ("load", Function),
            ("null", Constant),
            ("// c", Comment),
        ],
    );
    check(
        "typescript",
        "interface Foo { readonly a: string; } function f(x: number) {}",
        &[("interface", Keyword), ("Foo", Type), ("readonly", Keyword), ("string", Type)],
    );
}

#[test]
fn shell() {
    check(
        "shell",
        "#!/bin/bash\nfor f in *.txt; do echo \"n $f ${x:-1} $(date +%s)\" 'raw $y'; done # c\n\
         cat <<EOF | sort\nhello $USER\n  not EOF\nEOF\nNAME=val; ls --all a#b $((1 + 2))",
        &[
            ("#!/bin/bash", Comment),
            ("for", Keyword),
            ("echo", Function),
            ("$f", Attribute),
            ("${x:-1}", Attribute),
            ("$(", Operator),
            ("raw $y", String),
            ("done", Keyword),
            ("# c", Comment),
            ("sort", Text),
            ("hello ", String),
            ("$USER", Attribute),
            ("not EOF", String),
            ("NAME", Attribute),
            ("--all", Attribute),
            ("a#b", Text),
        ],
    );
}

#[test]
fn markup() {
    check(
        "html",
        "<!DOCTYPE html>\n<p class=\"a &amp; b\" id=x>t &lt; u</p><!-- c\nd -->",
        &[("<!DOCTYPE html>", Preprocessor), ("<p", Tag), ("class", Attribute), ("&amp;", Escape)],
    );
    check(
        "html",
        "<script>\nlet s = \"x</script><b>bold</b>\n<style>\np { color: #ff0; }\n</style><i>it</i>",
        &[
            ("let", Keyword),
            ("</script", Tag),
            ("bold", Text),
            ("color", Type),
            ("#ff0", Number),
            ("</style", Tag),
            ("<i", Tag),
            ("it", Text),
        ],
    );
    check(
        "xml",
        "<?xml version=\"1.0\"?>\n<a:b c='d'>&#10;<![CDATA[ <x> ]]></a:b>",
        &[
            ("<a:b", Tag),
            ("c", Attribute),
            ("'d'", String),
            ("&#10;", Escape),
            (" <x> ", String),
            ("</a:b>", Tag),
        ],
    );
    check(
        "markdown",
        "# Title\nsome **bold** and `code` [text](http://x)\n```rust\nfn\n```\nafter",
        &[
            ("# Title", Heading),
            ("**bold**", Emphasis),
            ("`code`", String),
            ("(http://x)", Link),
            ("fn", String),
            ("after", Text),
        ],
    );
}

#[test]
fn data_formats() {
    check(
        "css",
        "/* c */ a.big:hover > li { color: #fff; margin: 0 1.5em !important; background: url(a.png) }\n@media print { #x { top: 1px } }",
        &[
            ("/* c */", Comment),
            (".big", Attribute),
            (":hover", Function),
            ("li", Tag),
            ("color", Type),
            ("#fff", Number),
            ("1.5em", Number),
            ("!important", Keyword),
            ("url", Function),
            ("a.png", String),
            ("@media", Keyword),
            ("#x", Attribute),
            ("top", Type),
        ],
    );
    check(
        "json",
        "{\"key\": [\"va\\nl\", -1.5e3, true]}",
        &[
            ("\"key\"", Attribute),
            ("\"va", String),
            ("\\n", Escape),
            ("-1.5e3", Number),
            ("true", Constant),
        ],
    );
    check(
        "yaml",
        "---\n# note\nname: some text # end\nlist:\n  - 12\n  - \"q\\n\"\n  - http://a.b: no\nok: yes",
        &[
            ("---", Preprocessor),
            ("# note", Comment),
            ("name", Type),
            ("text", Text),
            ("# end", Comment),
            ("12", Number),
            ("\\n", Escape),
            ("yes", Constant),
        ],
    );
    check(
        "sql",
        "SELECT count(*), 'it''s' FROM \"T\" -- c\nwhere a >= 10 and b is NULL; $fn$ body $x$ \n end $fn$ select 1",
        &[
            ("SELECT", Keyword),
            ("count", Function),
            ("''", Escape),
            ("\"T\"", Attribute),
            ("-- c", Comment),
            ("where", Keyword),
            ("10", Number),
            ("NULL", Constant),
            (" end $fn$", String),
            ("select", Keyword),
        ],
    );
    check(
        "toml",
        "[a.b]\nkey = \"v\" # c\ndate = 2026-01-02\nm = '''\nx = 1'''\nz.y = true",
        &[
            ("[a.b]", Heading),
            ("key", Type),
            ("# c", Comment),
            ("2026-01-02", Number),
            ("x = 1'''", String),
            ("z.y", Type),
            ("true", Constant),
        ],
    );
    check(
        "ini",
        "; c\n[main]\nport = 80\nname=\"x\"",
        &[("; c", Comment), ("[main]", Heading), ("port", Type), ("80", Number), ("\"x\"", String)],
    );
}

#[test]
fn detection() {
    let id = |name: &str, first: &str| detect(name, first.as_bytes()).map(|l| l.id);
    assert_eq!(id("Main.RS", ""), Some("rust"));
    assert_eq!(id("a.b.py", ""), Some("python"));
    assert_eq!(id("Cargo.lock", ""), Some("toml"));
    assert_eq!(id(".bashrc", ""), Some("shell"));
    assert_eq!(id("run", "#!/usr/bin/env -S python3.12 -u"), Some("python"));
    assert_eq!(id("run", "#!/bin/sh\n"), Some("shell"));
    assert_eq!(id("page", "\u{feff}<!DOCTYPE HTML>"), Some("html"));
    assert_eq!(id("notes.txt", "hello"), None);
    assert_eq!(id("new 1", ""), None);
}

/// Random input must neither fail, nor hang, nor leave text without style,
/// and lexing must not depend on what was lexed before.
#[test]
fn random_input() {
    let pieces: Vec<&str> = "\" ' ` ''' \"\"\" { } ( ) [ ] < > </script> <script> <style> </style> <!-- --> /* */ // # $( ${ $(( << <<EOF EOF R\"( )\" r#\" \"# \\ \
        a if fn = : ; , . 1 0x $ @ % & * é 漢 \u{1} | - -- #! f\" {{ ~ $$ $a$"
        .split(' ')
        .collect();
    let mut seed = 7u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize % n
    };
    for l in all() {
        let mut lexer = Lexer::new(l.grammar());
        for _ in 0..30 {
            let (mut state, mut out) = (START, vec![]);
            for _ in 0..12 {
                let mut line = std::string::String::new();
                for _ in 0..random(12) {
                    line.push_str(pieces[random(pieces.len())]);
                    if random(3) == 0 {
                        line.push(' ');
                    }
                }
                let before = state;
                state = lexer.line(before, line.as_bytes(), &mut out);
                assert_eq!(
                    out.last().map_or(0, |t| t.end as usize),
                    line.len(),
                    "{}: {line}",
                    l.id
                );
                assert!(out.windows(2).all(|w| w[0].end < w[1].end), "{}: {line}", l.id);
                assert_eq!(lexer.line(before, line.as_bytes(), &mut out), state);
            }
        }
    }
}

/// Prints the speed; run with `--release -- --ignored --nocapture speed`.
#[test]
#[ignore = "measurement"]
fn speed() {
    let code = include_str!("lexer.rs");
    let mut lexer = Lexer::new(by_id("rust").unwrap().grammar());
    let (mut state, mut out) = (START, vec![]);
    let time = std::time::Instant::now();
    for line in code.lines().cycle().take(500_000) {
        state = lexer.line(state, line.as_bytes(), &mut out);
    }
    let lines = code.lines().count();
    let mb = code.len() as f64 / lines as f64 * 0.5;
    println!("{:.0} MB/s", mb / time.elapsed().as_secs_f64());
}

#[test]
fn cql_uses_the_sql_colours() {
    let sql = detect("Schema.CQL", b"").unwrap();
    assert_eq!(sql.id, "sql");
    check(
        sql.id,
        "// don't stop here\nCREATE TABLE IF NOT EXISTS shop.orders (id timeuuid PRIMARY KEY, \
         tags set<text>)\nWITH CLUSTERING ORDER BY (id DESC);\nSELECT writetime(tags) FROM shop.orders \
         WHERE id = :id ALLOW FILTERING; -- end",
        &[
            ("// don't stop here", Comment),
            ("CREATE", Keyword),
            ("timeuuid", Type),
            ("text", Type),
            ("CLUSTERING", Keyword),
            ("ALLOW", Keyword),
            ("FILTERING", Keyword),
            (":id", Attribute),
            ("-- end", Comment),
        ],
    );
}

/// The preview cuts text where tokens end, which must not be in a character.
#[test]
fn tokens_end_between_characters() {
    let pieces = [
        "é", "漢", "😀", "\u{301}", "\u{a0}", "ß", "x", "Z", "7", "_", " ", "\t", "\"", "'", "`",
        "\\", "/", "//", "/*", "*/", "<", ">", "<!--", "&", ";", "#", "$", "{", "}", "(", ")", "[",
        "]", "=", ":", "-", "---", "*", "**", "!", "@", "%", "|", "r#\"", "0x", "1e", "<<", "EOF",
        "<style>", "<script>", "</", "if", "[[",
    ];
    let mut seed = 7u64;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % n
    };
    for l in all() {
        let mut lexer = Lexer::new(l.grammar());
        let (mut state, mut tokens) = (START, vec![]);
        for i in 0..4000 {
            if i % 20 == 0 {
                state = START;
            }
            let parts: Vec<&str> = (0..next(14)).map(|_| pieces[next(pieces.len())]).collect();
            let line = parts.concat();
            state = lexer.line(state, line.as_bytes(), &mut tokens);
            for t in &tokens {
                assert!(line.is_char_boundary(t.end as usize), "{}: {line:?}: {tokens:?}", l.id);
            }
        }
    }
}
