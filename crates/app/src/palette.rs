//! Light and dark colours for the text area, read from data/palettes.toml.

use editor_syntax::Style;
use gtk::gdk::RGBA;
use std::collections::HashMap;

#[derive(Clone)]
pub struct Palette {
    pub text: RGBA,
    pub background: RGBA,
    pub current_line: RGBA,
    pub selection: RGBA,
    pub selection_unfocused: RGBA,
    pub caret: RGBA,
    pub line_number: RGBA,
    pub current_line_number: RGBA,
    pub search_match: RGBA,
    pub current_match: RGBA,
    pub bracket: RGBA,
    /// Lines that differ from another file, and the part that does.
    pub diff_changed: RGBA,
    pub diff_part: RGBA,
    /// Lines only this file has, and places where it lacks some.
    pub diff_extra: RGBA,
    pub diff_missing: RGBA,
    tokens: HashMap<Style, RGBA>,
}

fn mix(a: RGBA, b: RGBA, part: f32) -> RGBA {
    let m = |x: f32, y: f32| x + (y - x) * part;
    RGBA::new(m(a.red(), b.red()), m(a.green(), b.green()), m(a.blue(), b.blue()), 1.0)
}

impl Palette {
    pub fn load(dark: bool, high_contrast: bool) -> Self {
        let all: toml::Table = include_str!("../data/palettes.toml").parse().unwrap();
        let table = all[if dark { "dark" } else { "light" }].as_table().unwrap();
        let color = |v: &toml::Value| RGBA::parse(v.as_str().unwrap()).unwrap();
        let get = |key: &str| color(&table[key]);
        let tokens = table["tokens"].as_table().unwrap();
        let mut p = Self {
            text: get("text"),
            background: get("background"),
            current_line: get("current-line"),
            selection: get("selection"),
            selection_unfocused: get("selection-unfocused"),
            caret: get("caret"),
            line_number: get("line-number"),
            current_line_number: get("current-line-number"),
            search_match: get("match"),
            current_match: get("current-match"),
            bracket: get("bracket"),
            diff_changed: get("diff-changed"),
            diff_part: get("diff-part"),
            diff_extra: get("diff-extra"),
            diff_missing: get("diff-missing"),
            tokens: tokens
                .iter()
                .map(|(k, v)| (toml::Value::from(k.as_str()).try_into().unwrap(), color(v)))
                .collect(),
        };
        if high_contrast {
            p.text = if dark { RGBA::WHITE } else { RGBA::BLACK };
            p.background = if dark { RGBA::BLACK } else { RGBA::WHITE };
            p.line_number = p.text;
            p.current_line_number = p.text;
            p.caret = p.text;
            for c in p.tokens.values_mut() {
                *c = mix(*c, p.text, 0.5);
            }
        }
        p
    }

    pub fn token(&self, s: Style) -> RGBA {
        self.tokens.get(&s).copied().unwrap_or(self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: &RGBA) -> f32 {
        let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.red()) + 0.7152 * f(c.green()) + 0.0722 * f(c.blue())
    }

    fn contrast(a: &RGBA, b: &RGBA) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn all_text_is_readable() {
        for (dark, high, least) in
            [(false, false, 4.5), (true, false, 4.5), (false, true, 7.0), (true, true, 7.0)]
        {
            let p = Palette::load(dark, high);
            assert_eq!(p.tokens.len(), 15);
            let backgrounds = [p.background, p.current_line, p.diff_changed, p.diff_extra];
            for (name, c) in p
                .tokens
                .iter()
                .map(|(s, c)| (format!("{s:?}"), *c))
                .chain([("text".into(), p.text), ("line number".into(), p.line_number)])
            {
                for b in &backgrounds {
                    let r = contrast(&c, b);
                    assert!(r >= least, "{name}, dark={dark}, high={high}: {r:.2}");
                }
                // Coloured text must also stay readable when marked.
                for b in [p.selection, p.search_match, p.current_match, p.bracket, p.diff_part] {
                    let r = contrast(&c, &b);
                    assert!(
                        name == "line number" || r >= 3.0,
                        "{name} marked, dark={dark}: {r:.2}"
                    );
                }
            }
        }
    }
}
