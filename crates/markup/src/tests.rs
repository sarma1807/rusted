use super::*;

/// One line per paragraph, with looks shown as in Markdown.
fn show(text: &str, format: Format) -> Vec<String> {
    let spans = |s: &[Span]| -> String {
        s.iter()
            .map(|s| {
                let l = &s.look;
                let mut t = match &s.content {
                    Content::Text(t) => t.clone(),
                    Content::Image { source, alt, .. } => format!("![{alt}]({source})"),
                };
                for (on, m) in [
                    (l.bold, "*"),
                    (l.italic, "/"),
                    (l.code, "`"),
                    (l.strike, "~"),
                    (l.underline, "_"),
                    (l.shift > 0, "^"),
                ] {
                    if on {
                        t = format!("{m}{t}{m}");
                    }
                }
                l.link.as_ref().map_or(t.clone(), |u| format!("[{t}]({u})"))
            })
            .collect()
    };
    parse(text, format)
        .iter()
        .map(|p| {
            let text = match &p.kind {
                Kind::Text(s) => spans(s),
                Kind::Heading(n, s) => format!("H{n} {}", spans(s)),
                Kind::Code { language, text } => format!("<{language}>{text}"),
                Kind::Rule => "---".into(),
                Kind::Table(rows) => rows
                    .iter()
                    .map(|r| r.iter().map(|c| spans(&c.spans)).collect::<Vec<_>>().join("|"))
                    .collect::<Vec<_>>()
                    .join(" // "),
            };
            let marker = p.marker.as_ref().map_or(String::new(), |m| format!("{m} "));
            let quote = if p.quotes.is_empty() { "" } else { "> " };
            format!("{}{quote}{marker}{text}", "  ".repeat(p.indent as usize))
        })
        .collect()
}

#[test]
fn markdown() {
    let text = "---\ntitle: x\n---\n# Big *title*\n\nSome **bold** and `code`\nnext ~~gone~~ \
                [link](http://a.b).  \nnew line\n\n> quoted\n>\n> - in it\n\n3. three\n4. four\n   \
                - deep\n\n     more\n\n- [x] done\n- [ ] open\n\n```rust\nfn a() {\n\n}\n```\n\n---\n\n\
                |A|B|\n|-|-:|\n|1|**2**|\n\n![pic](a%20b.png)\n\n<b>raw</b> <script>bad()</script>";
    assert_eq!(
        show(text, Format::Markdown),
        [
            "H1 Big /title/",
            "Some *bold* and `code` next ~gone~ [link](http://a.b).\nnew line",
            "  > quoted",
            "    > ◦ in it",
            "  3. three",
            "  4. four",
            "    ◦ deep",
            "    more",
            "  ☑ done",
            "  ☐ open",
            "<rust>fn a() {\n\n}",
            "---",
            "*A*|*B* // 1|*2*",
            "![pic](a%20b.png)",
            "*raw*",
        ]
    );
    let Kind::Table(rows) = &parse(text, Format::Markdown)[12].kind else { panic!() };
    assert_eq!((rows[1][0].align, rows[1][1].align), (Align::Start, Align::End));
    assert!(rows[0][0].header && !rows[1][0].header);
}

#[test]
fn html() {
    let text = "<!doctype html><html><head><title>no</title><style>p{}</style></head><body \
                onload='x()'>loose   text<div>one<p>two<p id=here>three <i>four </i> five</div>\
                <ul><li>a<ul><li>b</ul><li></ul><pre>  x\n y</pre><dl><dt>T<dd>D</dl>\
                <p hidden>secret</p><form><input type=text><button>B</button></form>\
                <table><tr><th>h<td><p>1</p><p>2</p></table>&lt;&amp;&eacute;";
    assert_eq!(
        show(text, Format::Html),
        [
            "loose text",
            "one",
            "two",
            "three /four /five",
            "  • a",
            "    ◦ b",
            "  • ",
            "<>  x\n y",
            "*T*",
            "  D",
            "*h*|1\n2",
            "<&é",
        ]
    );
    assert_eq!(parse(text, Format::Html)[3].anchors, ["here"]);
}

#[test]
fn headings_can_be_linked_to() {
    let p = parse("# Getting Started!\n\n## A_b c-D é\n\n# Getting started", Format::Markdown);
    let names: Vec<_> = p.iter().map(|p| p.anchors[0].as_str()).collect();
    assert_eq!(names, ["getting-started", "a_b-c-d-é", "getting-started-1"]);
}

#[test]
fn hostile_input_is_survived() {
    for piece in ["<div>", "<ul><li>", "<blockquote>", "<table><tr><td>", "<b><i>", "> ", "- "] {
        for format in [Format::Html, Format::Markdown] {
            parse(&piece.repeat(3000), format);
        }
    }
    parse(
        "<ol start=9223372036854775807><li>a<li>b</ol><table><tr><td colspan=9999999999>",
        Format::Html,
    );
    assert!(parse("", Format::Markdown).is_empty());
}
