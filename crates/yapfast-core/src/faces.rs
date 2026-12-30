//! TextFaces, one of the window's built-in plugins: `;shrug` and its like
//! become their faces wherever they stand in a message.

/// Their names and faces, with what Discord would read as formatting escaped.
const FACES: [(&str, &str); 12] = [
    ("shrug", r"¯\\\_(ツ)\_/¯"),
    ("lenny", "( ͡° ͜ʖ ͡°)"),
    ("tableflip", "(╯°□°)╯︵ ┻━┻"),
    ("unflip", "┬─┬ノ( º \\_ ºノ)"),
    ("disapprove", r"ಠ\_ಠ"),
    ("bear", "ʕ•ᴥ•ʔ"),
    ("cry", "(ಥ﹏ಥ)"),
    ("happy", "(◕‿◕)"),
    ("fight", "(ง •̀_•́)ง"),
    ("sparkle", "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧"),
    ("sunglasses", "(⌐■_■)"),
    ("sleepy", "(－ω－) zzZ"),
];

/// `text` with its faces drawn, where it names any. A message with code in
/// it is left alone.
pub fn drawn(text: &str) -> Option<String> {
    if !text.contains(';') || text.contains('`') {
        return None;
    }
    let mut out = String::with_capacity(text.len() * 2);
    let mut changed = false;
    for part in text.split_inclusive(char::is_whitespace) {
        let word = part.trim_end();
        let face = word.strip_prefix(';').and_then(|name| {
            FACES
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(name))
        });
        match face {
            Some((_, face)) => {
                out.push_str(face);
                out.push_str(&part[word.len()..]);
                changed = true;
            }
            None => out.push_str(part),
        }
    }
    changed.then_some(out)
}
