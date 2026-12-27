//! Names of characters that cannot be seen, or that look like others.

const CONTROLS: [&str; 32] = [
    "null",
    "start of heading",
    "start of text",
    "end of text",
    "end of transmission",
    "enquiry",
    "acknowledge",
    "bell",
    "backspace",
    "tab",
    "line feed",
    "vertical tab",
    "form feed",
    "carriage return",
    "shift out",
    "shift in",
    "data link escape",
    "device control 1",
    "device control 2",
    "device control 3",
    "device control 4",
    "negative acknowledge",
    "synchronous idle",
    "end of transmission block",
    "cancel",
    "end of medium",
    "substitute",
    "escape",
    "file separator",
    "group separator",
    "record separator",
    "unit separator",
];

/// The name of a hidden character. `None` for visible ones, and for plain
/// spaces, tabs and line feeds, which are no surprise in a text.
pub fn name(c: char) -> Option<&'static str> {
    Some(match c {
        '\t' | '\n' => return None,
        '\0'..='\x1f' => CONTROLS[c as usize],
        '\x7f' => "delete",
        '\u{85}' => "next line",
        '\u{80}'..='\u{9f}' => "control character",
        '\u{a0}' => "no-break space",
        '\u{ad}' => "soft hyphen",
        '\u{34f}' => "combining grapheme joiner",
        '\u{61c}' => "Arabic letter mark",
        '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' => "Hangul filler",
        '\u{1680}' => "Ogham space",
        '\u{180e}' => "Mongolian vowel separator",
        '\u{2000}' | '\u{2002}' => "en space",
        '\u{2001}' | '\u{2003}' => "em space",
        '\u{2004}' => "three-per-em space",
        '\u{2005}' => "four-per-em space",
        '\u{2006}' => "six-per-em space",
        '\u{2007}' => "figure space",
        '\u{2008}' => "punctuation space",
        '\u{2009}' => "thin space",
        '\u{200a}' => "hair space",
        '\u{200b}' => "zero width space",
        '\u{200c}' => "zero width non-joiner",
        '\u{200d}' => "zero width joiner",
        '\u{200e}' => "left-to-right mark",
        '\u{200f}' => "right-to-left mark",
        '\u{2028}' => "line separator",
        '\u{2029}' => "paragraph separator",
        '\u{202a}' => "left-to-right embedding",
        '\u{202b}' => "right-to-left embedding",
        '\u{202c}' => "pop directional formatting",
        '\u{202d}' => "left-to-right override",
        '\u{202e}' => "right-to-left override",
        '\u{202f}' => "narrow no-break space",
        '\u{205f}' => "medium mathematical space",
        '\u{2060}' => "word joiner",
        '\u{2061}'..='\u{2064}' => "invisible operator",
        '\u{2066}' => "left-to-right isolate",
        '\u{2067}' => "right-to-left isolate",
        '\u{2068}' => "first strong isolate",
        '\u{2069}' => "pop directional isolate",
        '\u{206a}'..='\u{206f}' => "deprecated format character",
        '\u{3000}' => "ideographic space",
        '\u{feff}' => "byte order mark",
        '\u{fff9}'..='\u{fffb}' => "annotation mark",
        '\u{e0001}' | '\u{e0020}'..='\u{e007f}' => "tag character",
        _ => return None,
    })
}

/// The first hidden character in one user-visible character. Emoji are built
/// with joiners and tags, which belong there.
pub fn find(cluster: &str) -> Option<char> {
    if cluster == "\r\n" {
        return None;
    }
    let mut chars = cluster.chars().peekable();
    let flag = cluster.starts_with('\u{1f3f4}');
    while let Some(c) = chars.next() {
        let emoji = match c {
            '\u{200d}' => chars.peek().is_some_and(|n| *n >= '\u{2190}'),
            '\u{e0020}'..='\u{e007f}' => flag,
            _ => false,
        };
        if !emoji && name(c).is_some() {
            return Some(c);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_found_and_ordinary_text_is_not() {
        for text in ["a", " ", "\t", "\n", "\r\n", "é", "e\u{301}", "漢", "\u{fffd}", ""] {
            assert_eq!(find(text), None, "{text:?}");
        }
        // A family, a heart with a variation selector, and the flag of Wales.
        let wales = "🏴\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}";
        for text in ["👨\u{200d}👩\u{200d}👧", "❤\u{fe0f}", wales] {
            assert_eq!(find(text), None, "{text:?}");
        }
        assert_eq!(find("s\u{200c}"), Some('\u{200c}'));
        assert_eq!(find("a\u{200d}"), Some('\u{200d}'));
        assert_eq!(find("a\u{e0041}"), Some('\u{e0041}'));
        assert_eq!(find("\r"), Some('\r'));
        assert_eq!(name('\0'), Some("null"));
        assert_eq!(name('\x1b'), Some("escape"));
        assert_eq!(name('\x1f'), Some("unit separator"));
        assert_eq!(name('\u{202e}'), Some("right-to-left override"));
    }
}
