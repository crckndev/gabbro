//! Countdown, one of the window's built-in plugins: `;in 1h30m pizza` goes
//! out as Discord's own timer, which counts down for everyone who reads it.

/// What goes out in place of `text`, where it asks for a countdown from
/// `now`, in Unix seconds.
pub fn counted(text: &str, now: i64) -> Option<String> {
    let (name, rest) = text.strip_prefix(';')?.split_once(char::is_whitespace)?;
    if !name.eq_ignore_ascii_case("in") {
        return None;
    }
    let rest = rest.trim();
    let (long, said) = rest
        .split_once(char::is_whitespace)
        .map_or((rest, ""), |(long, said)| (long, said.trim_start()));
    let ends = now.checked_add(seconds(long)?)?;
    Some(if said.is_empty() {
        format!("⏳ <t:{ends}:R>")
    } else {
        format!("⏳ {said} <t:{ends}:R>")
    })
}

/// `90s`, `10m`, `1h30m`, `2d` or `1w` in seconds, up to a year.
fn seconds(long: &str) -> Option<i64> {
    const YEAR: i64 = 366 * 24 * 60 * 60;
    let mut total = 0_i64;
    let mut digits = String::new();
    for c in long.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c.to_ascii_lowercase() {
            's' => 1,
            'm' => 60,
            'h' => 60 * 60,
            'd' => 24 * 60 * 60,
            'w' => 7 * 24 * 60 * 60,
            _ => return None,
        };
        let count: i64 = digits.parse().ok()?;
        digits.clear();
        total = total.checked_add(count.checked_mul(unit)?)?;
    }
    (digits.is_empty() && (1..=YEAR).contains(&total)).then_some(total)
}
