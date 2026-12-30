//! FunText, one of the window's built-in plugins: a message that starts with
//! a style's name after a semicolon, as `;mock hello there`, goes out in it.

/// How a message is dressed up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// `hElLo`
    Mock,
    /// `ʜᴇʟʟᴏ`
    Tiny,
    /// `ｈｅｌｌｏ`
    Wide,
    /// `𝓱𝓮𝓵𝓵𝓸`
    Fancy,
    /// `ⓗⓔⓛⓛⓞ`
    Bubble,
    /// `ollǝɥ`, read from the end
    Flip,
    /// `hello 👏 there`
    Clap,
    /// `h3ll0`
    Leet,
    /// `olleh`
    Reverse,
    /// `h e l l o`
    Space,
    /// Each letter hidden on its own, to be clicked open.
    Spoiler,
}

const STYLES: [(&str, Style); 11] = [
    ("mock", Style::Mock),
    ("tiny", Style::Tiny),
    ("wide", Style::Wide),
    ("fancy", Style::Fancy),
    ("bubble", Style::Bubble),
    ("flip", Style::Flip),
    ("clap", Style::Clap),
    ("leet", Style::Leet),
    ("reverse", Style::Reverse),
    ("space", Style::Space),
    ("spoiler", Style::Spoiler),
];

/// Discord's longest message without Nitro.
const LONGEST: usize = 2000;

/// The style `text` asks for and what it says without asking.
pub fn asked(text: &str) -> Option<(Style, &str)> {
    let (name, said) = text.strip_prefix(';')?.split_once(char::is_whitespace)?;
    let said = said.trim_start();
    let (_, style) = STYLES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))?;
    (!said.is_empty()).then_some((*style, said))
}

/// `text`, as it goes to Discord, in `style`. Links, code, mentions, emoji
/// and times stay as they are, and so does a message it would make too long.
pub fn dressed(style: Style, text: &str) -> String {
    let mut pieces = pieces(text);
    let mut upper = false;
    if matches!(style, Style::Flip | Style::Reverse) {
        pieces.reverse();
    }
    let mut out = String::with_capacity(text.len() * 2);
    for (words, kept) in pieces {
        if kept {
            out.push_str(words);
            continue;
        }
        match style {
            Style::Mock => {
                for c in words.chars() {
                    if !c.is_alphabetic() {
                        out.push(c);
                    } else if upper {
                        out.extend(c.to_uppercase());
                        upper = false;
                    } else {
                        out.extend(c.to_lowercase());
                        upper = true;
                    }
                }
            }
            Style::Tiny => out.extend(words.chars().map(tiny)),
            Style::Wide => out.extend(words.chars().map(wide)),
            Style::Fancy => out.extend(words.chars().map(fancy)),
            Style::Bubble => out.extend(words.chars().map(bubble)),
            Style::Flip => out.extend(words.chars().rev().map(flipped)),
            Style::Leet => out.extend(words.chars().map(leet)),
            Style::Reverse => out.extend(words.chars().rev()),
            Style::Space => {
                for c in words.chars() {
                    out.push(c);
                    if c != '\n' {
                        out.push(' ');
                    }
                }
            }
            Style::Spoiler => {
                for c in words.chars() {
                    if c.is_alphanumeric() {
                        out.extend(['|', '|', c, '|', '|']);
                    } else {
                        out.push(c);
                    }
                }
            }
            Style::Clap => {
                for c in words.chars() {
                    if c == ' ' {
                        out.push_str(" 👏 ");
                    } else {
                        out.push(c);
                    }
                }
            }
        }
    }
    if out.chars().count() > LONGEST {
        return text.to_owned();
    }
    out
}

/// `text` in order, each piece with whether it must stay as it is.
fn pieces(text: &str) -> Vec<(&str, bool)> {
    let mut found = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let starts_word = text[..at].chars().next_back().is_none_or(char::is_whitespace);
        let kept = match c {
            '`' => code(rest),
            '<' => tag(rest),
            _ if starts_word => link(rest),
            _ => None,
        };
        match kept {
            Some(length) => {
                if from < at {
                    found.push((&text[from..at], false));
                }
                found.push((&rest[..length], true));
                at += length;
                from = at;
            }
            None => at += c.len_utf8(),
        }
    }
    if from < text.len() {
        found.push((&text[from..], false));
    }
    found
}

/// How long the code `rest` starts with is, its backticks counted.
fn code(rest: &str) -> Option<usize> {
    let ticks = rest.bytes().take_while(|byte| *byte == b'`').count();
    let end = rest[ticks..].find(&rest[..ticks])?;
    Some(ticks + end + ticks)
}

/// How long the mention, emoji, time or bare link `rest` starts with is.
fn tag(rest: &str) -> Option<usize> {
    const KINDS: [&str; 7] = ["<@", "<#", "<:", "<a:", "<t:", "</", "<http"];
    KINDS.iter().find(|kind| rest.starts_with(**kind))?;
    let end = rest.find('>')?;
    // A name with spaces is only ever a command's.
    let whole = !rest[..end].contains(char::is_whitespace) || rest.starts_with("</");
    whole.then_some(end + 1)
}

/// How long the word `rest` starts with is, where a link is in it.
fn link(rest: &str) -> Option<usize> {
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    rest[..end].contains("://").then_some(end)
}

/// The letter as far after `first` as `c` is after `base`.
fn moved(c: char, base: char, first: u32) -> char {
    char::from_u32(first + (c as u32 - base as u32)).unwrap_or(c)
}

fn tiny(c: char) -> char {
    const SMALL: [char; 26] = [
        'ᴀ', 'ʙ', 'ᴄ', 'ᴅ', 'ᴇ', 'ꜰ', 'ɢ', 'ʜ', 'ɪ', 'ᴊ', 'ᴋ', 'ʟ', 'ᴍ', 'ɴ', 'ᴏ', 'ᴘ', 'ǫ', 'ʀ',
        'ꜱ', 'ᴛ', 'ᴜ', 'ᴠ', 'ᴡ', 'x', 'ʏ', 'ᴢ',
    ];
    let c = c.to_ascii_lowercase();
    if c.is_ascii_lowercase() {
        SMALL[c as usize - 'a' as usize]
    } else {
        c
    }
}

fn wide(c: char) -> char {
    match c {
        ' ' => '\u{3000}',
        '!'..='~' => moved(c, '!', 0xff01),
        _ => c,
    }
}

fn fancy(c: char) -> char {
    match c {
        'A'..='Z' => moved(c, 'A', 0x1d4d0),
        'a'..='z' => moved(c, 'a', 0x1d4ea),
        _ => c,
    }
}

fn bubble(c: char) -> char {
    match c {
        'A'..='Z' => moved(c, 'A', 0x24b6),
        'a'..='z' => moved(c, 'a', 0x24d0),
        '1'..='9' => moved(c, '1', 0x2460),
        '0' => '⓪',
        _ => c,
    }
}

fn leet(c: char) -> char {
    match c.to_ascii_lowercase() {
        'a' => '4',
        'e' => '3',
        'i' => '1',
        'o' => '0',
        's' => '5',
        't' => '7',
        _ => c,
    }
}

fn flipped(c: char) -> char {
    const TURNED: [char; 26] = [
        'ɐ', 'q', 'ɔ', 'p', 'ǝ', 'ɟ', 'ƃ', 'ɥ', 'ᴉ', 'ɾ', 'ʞ', 'l', 'ɯ', 'u', 'o', 'd', 'b', 'ɹ',
        's', 'ʇ', 'n', 'ʌ', 'ʍ', 'x', 'ʎ', 'z',
    ];
    let c = c.to_ascii_lowercase();
    match c {
        'a'..='z' => TURNED[c as usize - 'a' as usize],
        '?' => '¿',
        '!' => '¡',
        '.' => '˙',
        ',' => '\'',
        '\'' => ',',
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '6' => '9',
        '9' => '6',
        _ => c,
    }
}
