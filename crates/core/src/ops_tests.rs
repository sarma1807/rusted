use super::*;
use crate::{
    block::{Base, Fill, Numbers, fill},
    document::Eol,
    selection::Block,
    testing::Rng,
    text::Text,
};

fn doc(s: &str) -> Document {
    Document::new(Text::from_bytes(s), Eol::detect(s.as_bytes()))
}

fn content(d: &Document) -> String {
    String::from_utf8(d.text().read(0..d.text().len()).unwrap()).unwrap()
}

fn at(o: u64) -> Selection {
    Selection::caret(Caret::at(o))
}

fn range(a: u64, b: u64) -> Selection {
    Selection::caret(Caret::new(a, b))
}

fn block(l0: u64, c0: u64, l1: u64, c1: u64) -> Selection {
    Selection::Block(Block { anchor: (l0, c0), head: (l1, c1) })
}

/// The text after `f`, having checked that one undo restores everything.
fn run(text: &str, sel: Selection, f: &dyn Fn(&mut Document, &mut Selection)) -> String {
    let (mut d, mut s) = (doc(text), sel);
    let before = s.clone();
    f(&mut d, &mut s);
    let result = content(&d);
    if d.undo(&mut s) {
        assert_eq!((content(&d).as_str(), s), (text, before), "undo");
    }
    result
}

#[test]
fn typing_is_one_undo_step_until_the_cursor_moves() {
    let mut d = doc("");
    let mut s = at(0);
    for c in ["a", "b", "c"] {
        insert(&mut d, &mut s, c.as_bytes(), true).unwrap();
    }
    move_carets(&d, &mut s, Motion::Left, false).unwrap();
    insert(&mut d, &mut s, b"X", true).unwrap();
    assert_eq!(content(&d), "abXc");
    assert!(d.undo(&mut s));
    assert_eq!((content(&d).as_str(), &s), ("abc", &at(2)));
    assert!(d.undo(&mut s));
    assert_eq!(content(&d), "");
    assert!(!d.is_modified() && !d.undo(&mut s));
    assert!(d.redo(&mut s) && d.redo(&mut s) && !d.redo(&mut s));
    assert_eq!((content(&d).as_str(), &s), ("abXc", &at(3)));
}

#[test]
fn undo_history_survives_saving() {
    let mut d = doc("one");
    let mut s = at(3);
    insert(&mut d, &mut s, b"!", true).unwrap();
    d.mark_saved(d.revision());
    assert!(!d.is_modified());
    insert(&mut d, &mut s, b"?", true).unwrap();
    d.undo(&mut s);
    assert!(!d.is_modified(), "typing after a save must be its own step");
    d.undo(&mut s);
    assert!(d.is_modified());
    assert_eq!(content(&d), "one");
}

#[test]
fn moving_respects_characters_words_and_line_endings() {
    let d = doc("  foo_1 (é\u{301}漢)\r\nx\n");
    let go = |from: u64, m| {
        let mut s = at(from);
        move_carets(&d, &mut s, m, false).unwrap();
        s.main().unwrap().head
    };
    assert_eq!(go(0, Motion::WordRight), 2);
    assert_eq!(go(2, Motion::WordRight), 8);
    assert_eq!(go(8, Motion::WordLeft), 2);
    assert_eq!(go(9, Motion::Right), 13); // é with a combining accent
    assert_eq!(go(13, Motion::Left), 9);
    assert_eq!(go(17, Motion::Right), 19); // CR LF counts as one
    assert_eq!(go(19, Motion::Left), 17);
    assert_eq!(go(10, Motion::LineStart), 2);
    assert_eq!(go(2, Motion::LineStart), 0);
    assert_eq!(go(0, Motion::LineEnd), 17);
    assert_eq!(go(20, Motion::Right), 21);
    assert_eq!(go(21, Motion::Right), 21);
}

#[test]
fn vertical_moves_remember_the_column() {
    let d = doc("long line\nx\nlong line");
    let mut s = at(7);
    move_carets(&d, &mut s, Motion::Down(1), false).unwrap();
    assert_eq!(s.main().unwrap().head, 11);
    move_carets(&d, &mut s, Motion::Down(1), true).unwrap();
    assert_eq!(s.main().unwrap(), Caret { anchor: 11, head: 19, goal: Some(7) });
}

#[test]
fn several_carets_edit_together() {
    let mut d = doc("a\nb\nc");
    let mut s = at(1);
    add_caret(&d, &mut s, true).unwrap();
    add_caret(&d, &mut s, true).unwrap();
    insert(&mut d, &mut s, b"12", true).unwrap();
    assert_eq!(content(&d), "a12\nb12\nc12");
    delete(&mut d, &mut s, Motion::Left).unwrap();
    assert_eq!(content(&d), "a1\nb1\nc1");
    paste(&mut d, &mut s, b"x\ny\nz", false).unwrap();
    assert_eq!(content(&d), "a1x\nb1y\nc1z");
    delete(&mut d, &mut s, Motion::WordLeft).unwrap();
    assert_eq!(content(&d), "\n\n");
}

#[test]
fn newline_keeps_indentation() {
    let mut d = doc("\tif {}\r\n");
    let mut s = at(5);
    newline(&mut d, &mut s, "\t").unwrap();
    assert_eq!(content(&d), "\tif {\r\n\t\t\r\n\t}\r\n");
    assert_eq!(s, at(9));
}

#[test]
fn line_operations() {
    let up = |d: &mut Document, s: &mut Selection| move_lines(d, s, false).unwrap();
    let down = |d: &mut Document, s: &mut Selection| move_lines(d, s, true).unwrap();
    assert_eq!(run("a\nb\nc", at(4), &up), "a\nc\nb");
    assert_eq!(run("a\nb\nc", at(2), &down), "a\nc\nb");
    assert_eq!(run("a\nb\nc", at(0), &up), "a\nb\nc");
    assert_eq!(run("a\r\nb", at(3), &up), "b\r\na");
    assert_eq!(run("a\nb", at(3), &|d, s| duplicate_lines(d, s).unwrap()), "a\nb\nb");
    assert_eq!(run("a\nb\nc\n", range(0, 4), &|d, s| delete_lines(d, s).unwrap()), "c\n");
    assert_eq!(run("a\nb", at(2), &|d, s| delete_lines(d, s).unwrap()), "a");
    assert_eq!(run("a\n  b\nc", range(0, 6), &|d, s| join_lines(d, s).unwrap()), "a b\nc");
    assert_eq!(run("c\na\nb\n", at(0), &|d, s| sort_lines(d, s).unwrap()), "a\nb\nc\n");
    assert_eq!(run("a \t\r\nb  ", at(0), &|d, s| trim_trailing(d, s).unwrap()), "a\r\nb");
    assert_eq!(run("a\n\nb", range(0, 4), &|d, s| indent(d, s, "  ").unwrap()), "  a\n\n  b");
    assert_eq!(run("     a\n \tb", range(0, 10), &|d, s| outdent(d, s).unwrap()), " a\nb");
    let comment = |d: &mut Document, s: &mut Selection| toggle_comment(d, s, "//").unwrap();
    assert_eq!(run("  a\n    b", range(0, 9), &comment), "  // a\n  //   b");
    assert_eq!(run("  // a\n  //b", range(0, 12), &comment), "  a\n  b");
    assert_eq!(run("ab éa", at(5), &|d, s| change_case(d, s, Case::Upper).unwrap()), "ab ÉA");
    let proper = |d: &mut Document, s: &mut Selection| change_case(d, s, Case::Proper).unwrap();
    let text = "heLLO wORLD\n\"élan\" DON'T 'quoted' well-known";
    let end = text.len() as u64;
    let want = "Hello World\n\"Élan\" Don't 'Quoted' Well-Known";
    assert_eq!(run(text, range(0, end), &proper), want);
    assert_eq!(run("one two three", range(4, 13), &proper), "one Two Three");
    assert_eq!(run("one two\nTHREE four", block(0, 0, 1, 5), &proper), "One Two\nThree four");
}

#[test]
fn brackets_match_both_ways() {
    let d = doc("f(a[1], (b)) }");
    assert_eq!(matching_bracket(&d, 1).unwrap(), Some((1, 11)));
    assert_eq!(matching_bracket(&d, 12).unwrap(), Some((11, 1)));
    assert_eq!(matching_bracket(&d, 13).unwrap(), None);
    assert_eq!(matching_bracket(&d, 0).unwrap(), None);
}

#[test]
fn column_typing_deleting_and_short_lines() {
    let mut d = doc("abcd\nx\nabcd");
    let mut s = block(0, 2, 2, 2);
    insert(&mut d, &mut s, b"1", true).unwrap();
    insert(&mut d, &mut s, b"2", true).unwrap();
    assert_eq!(content(&d), "ab12cd\nx 12\nab12cd");
    assert_eq!(s, block(0, 4, 2, 4));
    delete(&mut d, &mut s, Motion::Left).unwrap();
    assert_eq!(content(&d), "ab1cd\nx 1\nab1cd");
    let mut s = block(2, 5, 0, 1); // dragged up and to the left
    delete(&mut d, &mut s, Motion::Right).unwrap();
    assert_eq!(content(&d), "a\nx\na");
    for _ in 0..3 {
        d.undo(&mut s);
    }
    assert_eq!(content(&d), "abcd\nx\nabcd");
}

#[test]
fn column_edits_split_tabs() {
    let mut d = doc("\tz\nabcdef");
    let mut s = block(0, 2, 1, 2);
    insert(&mut d, &mut s, b"|", true).unwrap();
    assert_eq!(content(&d), "  |  z\nab|cdef");
    let d2 = doc("\tz\nabcdef");
    let copied = selected_text(&d2, &block(0, 1, 1, 3)).unwrap().0;
    assert_eq!(copied, b"  \nbc");
    let mut d2 = d2;
    delete(&mut d2, &mut block(0, 1, 1, 3), Motion::Left).unwrap();
    assert_eq!(content(&d2), "  z\nadef");
}

#[test]
fn block_paste_adds_lines_when_needed() {
    let mut d = doc("ab\ncd");
    let mut s = at(1);
    paste(&mut d, &mut s, b"1\n22\n3", true).unwrap();
    assert_eq!(content(&d), "a1b\nc22d\n 3");
    let mut d = doc("ab\ncd");
    paste(&mut d, &mut block(0, 0, 1, 1), b"--", false).unwrap();
    assert_eq!(content(&d), "--b\n--d");
}

#[test]
fn column_insert_numbers_and_strings() {
    let numbers = |start, step, repeat, digits, base| {
        Fill::Numbers(Numbers { start, step, repeat, digits, base, uppercase: true })
    };
    let run = |f: &Fill| {
        let mut d = doc("a\nb\nc\nd");
        fill(&mut d, &mut at(1), f, 4).unwrap();
        content(&d)
    };
    assert_eq!(run(&numbers(8, 1, 1, 3, Base::Decimal)), "a008\nb009\nc010\nd011");
    assert_eq!(run(&numbers(1, -2, 2, 0, Base::Decimal)), "a1\nb1\nc-1\nd-1");
    assert_eq!(run(&numbers(9, 1, 1, 0, Base::Hex)), "a9\nbA\ncB\ndC");
    assert_eq!(run(&numbers(1, 1, 1, 2, Base::Binary)), "a01\nb10\nc11\nd100");
    assert_eq!(run(&numbers(7, 1, 1, 0, Base::Octal)), "a7\nb10\nc11\nd12");
    assert_eq!(run(&Fill::Text("--".into())), "a--\nb--\nc--\nd--");
    assert_eq!(run(&Fill::List(vec!["x".into(), "yy".into()])), "ax\nbyy\ncx\ndyy");
}

/// Column edits on plain ASCII, checked against a simple grid of characters.
#[test]
fn random_column_edits_match_a_grid() {
    let mut rng = Rng(7);
    for _ in 0..300 {
        let lines: Vec<Vec<u8>> = (0..1 + rng.below(12))
            .map(|_| (0..rng.below(20)).map(|i| b'a' + (i % 26) as u8).collect())
            .collect();
        let mut d = doc(std::str::from_utf8(&lines.join(&b'\n')).unwrap());
        let (l0, l1) = (rng.below(lines.len()), rng.below(lines.len()));
        let (c0, c1) = (rng.below(22), rng.below(22));
        let new = &b"XYZ"[..rng.below(4)];
        let mut s = block(l0 as u64, c0 as u64, l1 as u64, c1 as u64);
        if new.is_empty() {
            if c0 == c1 {
                continue;
            }
            delete(&mut d, &mut s, Motion::Left).unwrap();
        } else {
            insert(&mut d, &mut s, new, false).unwrap();
        }
        let (left, right) = (c0.min(c1), c0.max(c1));
        let mut model = lines.clone();
        for l in &mut model[l0.min(l1)..=l0.max(l1)] {
            if l.len() < left {
                if new.is_empty() {
                    continue;
                }
                l.resize(left, b' ');
            }
            let end = right.min(l.len());
            l.splice(left..end, new.iter().copied());
        }
        assert_eq!(content(&d).as_bytes(), model.join(&b'\n'));
        d.undo(&mut s);
        assert_eq!(content(&d).as_bytes(), lines.join(&b'\n'));
    }
}

/// Runs random operations, then checks that undo and redo restore every step.
#[test]
fn random_operations_undo_and_redo_exactly() {
    let run = |seed: u64| {
        let mut rng = Rng(seed);
        let start = String::from_utf8(rng.text(400)).unwrap();
        let mut d = doc(&start);
        let mut s = at(0);
        let mut states = vec![(content(&d), d.revision())];
        for _ in 0..250 {
            let len = d.text().len() as usize;
            if rng.below(3) == 0 {
                let mut pick = |d: &Document| d.char_boundary(rng.below(len + 1) as u64).unwrap();
                let carets = vec![Caret::new(pick(&d), pick(&d)), Caret::at(pick(&d))];
                s = if carets[0].head % 3 == 0 {
                    let last = d.text().lines() - 1;
                    block(carets[0].anchor % (last + 1), 2, carets[1].head % (last + 1), 5)
                } else {
                    Selection::carets(carets, 0)
                };
            }
            let word = rng.text(6);
            let op = rng.below(18);
            let old = (content(&d), s.clone());
            match op {
                0..=3 => insert(&mut d, &mut s, &word, true),
                4 => delete(&mut d, &mut s, Motion::Left),
                5 => delete(&mut d, &mut s, Motion::WordRight),
                6 => newline(&mut d, &mut s, "\t"),
                7 => move_lines(&mut d, &mut s, true),
                8 => duplicate_lines(&mut d, &mut s),
                9 => delete_lines(&mut d, &mut s),
                10 => join_lines(&mut d, &mut s),
                11 => outdent(&mut d, &mut s),
                12 => toggle_comment(&mut d, &mut s, "#"),
                13 => paste(&mut d, &mut s, &word, true),
                14 => move_lines(&mut d, &mut s, false),
                15 => overwrite(&mut d, &mut s, &word),
                16 => remove_duplicate_lines(&mut d, &mut s),
                _ => move_carets(&d, &mut s, Motion::Down(2), true),
            }
            .unwrap();
            let now = content(&d); // also proves the text is valid UTF-8
            if let Selection::Carets(c, main) = &s {
                assert!(*main < c.len());
                for c in c {
                    assert!(
                        now.is_char_boundary(c.head as usize),
                        "op {op} {old:?} -> {now:?} {s:?}"
                    );
                    assert!(
                        now.is_char_boundary(c.anchor as usize),
                        "op {op} {old:?} -> {now:?} {s:?}"
                    );
                }
            }
            if d.revision() != states.last().unwrap().1 {
                states.push((now, d.revision()));
            }
        }
        let expect = |d: &Document| {
            let known = states.iter().find(|x| x.1 == d.revision()).expect("unknown revision");
            assert_eq!(content(d), known.0);
        };
        while d.undo(&mut s) {
            expect(&d);
        }
        assert_eq!(content(&d), start);
        while d.redo(&mut s) {
            expect(&d);
        }
        assert_eq!(content(&d), states.last().unwrap().0);
    };
    std::thread::scope(|scope| {
        for seed in 1..=24 {
            scope.spawn(move || run(seed));
        }
    });
}

#[test]
fn a_million_line_column_edit_is_quick() {
    let mut d = doc(&"some text here\n".repeat(1_000_000));
    let mut s = block(0, 4, 999_999, 4);
    let start = std::time::Instant::now();
    insert(&mut d, &mut s, b"|", true).unwrap();
    let took = start.elapsed();
    println!("column edit of 1,000,000 lines: {took:?}");
    assert_eq!(d.text().len(), 16_000_000);
    d.undo(&mut s);
    assert_eq!(d.text().len(), 15_000_000);
}

#[test]
fn overwriting_replaces_characters_but_not_line_ends() {
    let over = |t: &'static str| {
        move |d: &mut Document, s: &mut Selection| overwrite(d, s, t.as_bytes()).unwrap()
    };
    assert_eq!(run("abc", at(1), &over("X")), "aXc");
    assert_eq!(run("ab\ncd", at(2), &over("X")), "abX\ncd");
    assert_eq!(run("ab\r\ncd", at(1), &over("XYZ")), "aXYZ\r\ncd");
    assert_eq!(run("ab", at(2), &over("X")), "abX");
    assert_eq!(run("", at(0), &over("X")), "X");
    // An accent of its own goes together with its letter.
    assert_eq!(run("e\u{301}bc", at(0), &over("é")), "ébc");
    assert_eq!(run("😀bc", at(0), &over("漢字")), "漢字c");
    assert_eq!(run("abcd", range(1, 3), &over("X")), "aXd");
    assert_eq!(run("abc\nabc", block(0, 1, 1, 1), &over("X")), "aXbc\naXbc");

    // Several cursors, next to each other and at the end of a line.
    let mut d = doc("abcd\nef");
    let mut s = Selection::carets([0, 1, 4, 5].map(Caret::at).to_vec(), 0);
    overwrite(&mut d, &mut s, b"X").unwrap();
    assert_eq!(content(&d), "XXcdX\nXf");
    assert_eq!(s, Selection::carets([1, 2, 5, 7].map(Caret::at).to_vec(), 0));
}

#[test]
fn overwriting_is_one_undo_step() {
    let mut d = doc("abcd");
    let mut s = at(1);
    for c in ["X", "Y", "Z", "!"] {
        overwrite(&mut d, &mut s, c.as_bytes()).unwrap();
    }
    assert_eq!((content(&d).as_str(), &s), ("aXYZ!", &at(5)));
    assert!(d.undo(&mut s));
    assert_eq!((content(&d).as_str(), &s), ("abcd", &at(1)));
    assert!(!d.can_undo());
    assert!(d.redo(&mut s));
    assert_eq!(content(&d), "aXYZ!");
}

#[test]
fn removing_duplicate_lines_sorts_and_ignores_case() {
    let unique = |d: &mut Document, s: &mut Selection| remove_duplicate_lines(d, s).unwrap();
    assert_eq!(run("pear\napple\nApple\nPear\nfig", at(0), &unique), "apple\nfig\npear");
    assert_eq!(run("Apple\napple\nAPPLE\n", at(0), &unique), "Apple\n");
    assert_eq!(run("Zebra\napple\nÉté\nété\n", at(0), &unique), "apple\nZebra\nÉté\n");
    assert_eq!(run("a\n\na \n\n", at(0), &unique), "\na\na \n");
    // Sorted already, with and without duplicates.
    assert_eq!(run("a\nb\nb\nc", at(0), &unique), "a\nb\nc");
    let mut d = doc("a\nB\nc\n");
    let mut s = at(2);
    unique(&mut d, &mut s);
    assert!(!d.is_modified() && s == at(2));
    // Only the selected lines, and the line endings of the document.
    assert_eq!(run("z\nb\nB\na\nb\n", range(2, 7), &unique), "z\na\nb\nb\n");
    assert_eq!(run("b\r\na\r\nB\r\n", at(0), &unique), "a\r\nb\r\n");
    assert_eq!(run("", at(0), &unique), "");

    let mut d = doc("b\na\nB\nb\n");
    let mut s = at(3);
    unique(&mut d, &mut s);
    assert_eq!(content(&d), "a\nb\n");
    assert!(d.undo(&mut s));
    assert_eq!((content(&d).as_str(), &s), ("b\na\nB\nb\n", &at(3)));
    assert!(!d.can_undo());
}
