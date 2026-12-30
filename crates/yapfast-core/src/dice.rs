//! QuickRoll, one of the window's built-in plugins: `;roll 2d20+3`, `;coin`
//! and `;8ball will I win?` send what came of it.

const ANSWERS: [&str; 12] = [
    "It is certain.",
    "Without a doubt.",
    "Yes, definitely.",
    "Most likely.",
    "Signs point to yes.",
    "Ask again later.",
    "Better not tell you now.",
    "Concentrate and ask again.",
    "Don't count on it.",
    "My reply is no.",
    "Outlook not so good.",
    "Very doubtful.",
];

/// What goes out in place of `text`, where it asks for a throw.
pub fn thrown(text: &str) -> Option<String> {
    let asked = text.strip_prefix(';')?.trim_end();
    let (name, rest) = asked
        .split_once(char::is_whitespace)
        .map_or((asked, ""), |(name, rest)| (name, rest.trim()));
    match name.to_ascii_lowercase().as_str() {
        "roll" => roll(if rest.is_empty() { "1d6" } else { rest }),
        "coin" if rest.is_empty() => {
            let side = if below(2) == 0 { "Heads" } else { "Tails" };
            Some(format!("🪙 **{side}**"))
        }
        "8ball" => {
            let answer = ANSWERS[below(ANSWERS.len() as u64) as usize];
            Some(if rest.is_empty() {
                format!("🎱 {answer}")
            } else {
                format!("{rest}\n🎱 {answer}")
            })
        }
        _ => None,
    }
}

/// `2d20+3`, `d8` or `100`: how many dice, their sides and what's added. At
/// most 20 dice of 1,000 sides.
fn roll(asked: &str) -> Option<String> {
    let asked = asked.replace(' ', "").to_ascii_lowercase();
    let (dice, added) = match asked.find(['+', '-']) {
        Some(at) => (&asked[..at], asked[at..].parse::<i64>().ok()?),
        None => (asked.as_str(), 0),
    };
    let (count, sides) = match dice.split_once('d') {
        Some(("", sides)) => (1, sides),
        Some((count, sides)) => (count.parse::<usize>().ok()?, sides),
        None => (1, dice),
    };
    let sides = sides.parse::<u64>().ok()?;
    if !(1..=20).contains(&count) || !(2..=1000).contains(&sides) || added.abs() > 10_000 {
        return None;
    }
    let throws: Vec<i64> = (0..count).map(|_| below(sides) as i64 + 1).collect();
    let total = throws.iter().sum::<i64>() + added;
    let sum = match added {
        0 => String::new(),
        1.. => format!("+{added}"),
        _ => added.to_string(),
    };
    let name = format!("{count}d{sides}{sum}");
    if count == 1 && added == 0 {
        return Some(format!("🎲 {name}: **{total}**"));
    }
    let each: Vec<String> = throws.iter().map(i64::to_string).collect();
    Some(format!("🎲 {name}: ({}){sum} = **{total}**", each.join(" + ")))
}

/// A number under `end`, any as likely as another.
fn below(end: u64) -> u64 {
    // The last 62 bits of a random id are all random.
    let random = uuid::Uuid::new_v4().as_u128() as u64 & ((1 << 62) - 1);
    random % end
}
