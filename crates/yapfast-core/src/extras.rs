//! What the window's built-in plugins ask of the core: which of them are on
//! ([`Flags`]), and what they do to a message as it's sent.

use std::borrow::Cow;

use chrono::{DateTime, Local, NaiveTime, TimeZone};

/// Those of the built-in plugins whose work is the core's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// A time in backticks goes out as Discord's timestamp, which everyone
    /// reads in their own time zone.
    pub send_timestamps: bool,
    /// `;mock hello` goes out as `hElLo` (`fun_text`).
    pub fun_text: bool,
    /// `;roll 2d6` goes out as what was thrown (`dice`).
    pub dice: bool,
    /// `;shrug` goes out as its face (`faces`).
    pub faces: bool,
    /// `;in 10m pizza` goes out as a timer (`countdown`).
    pub countdown: bool,
    /// Files go out under names that say nothing.
    pub anonymise_files: bool,
    /// Links to messages show what they lead to.
    pub message_links: bool,
    /// Says when a friend, a server or a group is gone without this
    /// account's doing.
    pub relationships: bool,
    /// Custom emoji this account can't use go out as small pictures.
    pub fake_emoji: bool,
    /// A DM call this account is alone in goes on past Discord's 3 minutes.
    pub stay_in_calls: bool,
    /// Mentions carry the person's picture, or the role's.
    pub mention_pictures: bool,
    /// The DM list goes without its Quests row.
    pub no_quests: bool,
}

/// The ones the channels' own tasks ask about, as last set.
static LINKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ANONYMOUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STAYS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PICTURED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set(flags: Flags) {
    use std::sync::atomic::Ordering::Relaxed;
    LINKS.store(flags.message_links, Relaxed);
    ANONYMOUS.store(flags.anonymise_files, Relaxed);
    STAYS.store(flags.stay_in_calls, Relaxed);
    PICTURED.store(flags.mention_pictures, Relaxed);
}

pub fn pictures_mentions() -> bool {
    PICTURED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn stays_in_calls() -> bool {
    STAYS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn shows_message_links() -> bool {
    LINKS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn anonymises_files() -> bool {
    ANONYMOUS.load(std::sync::atomic::Ordering::Relaxed)
}

/// `text` with each time in backticks (`` `10:30 PM` ``, `` `22:30` ``) as a
/// timestamp of Discord's: today's, or tomorrow's once it has passed.
pub fn with_timestamps(text: &str, now: DateTime<Local>) -> Cow<'_, str> {
    if !text.contains('`') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else { break };
        let (said, next) = (&after[..end], &after[end + 1..]);
        // A block's fence is three of them, and nothing in it is a time.
        let fence = start
            .checked_sub(1)
            .is_some_and(|at| rest.as_bytes()[at] == b'`')
            || next.starts_with('`')
            || said.is_empty();
        match timestamp(said, now).filter(|_| !fence) {
            Some(stamp) => {
                out.push_str(&rest[..start]);
                out.push_str(&stamp);
                changed = true;
            }
            None => out.push_str(&rest[..=(start + 1 + end)]),
        }
        rest = next;
    }
    if !changed {
        return Cow::Borrowed(text);
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn timestamp(said: &str, now: DateTime<Local>) -> Option<String> {
    let said = said.trim().to_ascii_uppercase().replace(' ', "");
    let (clock, half) = match said.strip_suffix("AM").map(|clock| (clock, Some(false))) {
        Some(morning) => morning,
        None => match said.strip_suffix("PM") {
            Some(clock) => (clock, Some(true)),
            None => (said.as_str(), None),
        },
    };
    let (hours, minutes) = clock.split_once(':')?;
    let digits =
        |text: &str| (1..=2).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    if !digits(hours) || minutes.len() != 2 || !digits(minutes) {
        return None;
    }
    let (mut hours, minutes): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    if let Some(evening) = half {
        if !(1..=12).contains(&hours) {
            return None;
        }
        hours = hours % 12 + if evening { 12 } else { 0 };
    }
    let time = NaiveTime::from_hms_opt(hours, minutes, 0)?;
    let on = |days: i64| {
        let day = now.date_naive() + chrono::Duration::days(days);
        Local.from_local_datetime(&day.and_time(time)).earliest()
    };
    let at = on(0).filter(|at| *at >= now).or_else(|| on(1))?;
    Some(format!("<t:{}:t>", at.timestamp()))
}

/// `text` with each of `emoji` in it, as `<:name:id>`, as its picture's link
/// behind its name, which Discord shows as a small picture.
pub fn with_linked_emoji<'a>(
    text: &str,
    emoji: impl IntoIterator<Item = &'a crate::chat::CustomEmoji>,
) -> String {
    let mut out = text.to_owned();
    for emoji in emoji {
        let name = emoji.text.trim_matches(':');
        let kind = if emoji.animated { "a" } else { "" };
        let tag = format!("<{kind}:{name}:{}>", emoji.id);
        if !out.contains(&tag) {
            continue;
        }
        let moving = if emoji.animated { "&animated=true" } else { "" };
        let link = format!(
            "[{name}](https://cdn.discordapp.com/emojis/{}.webp?size=48{moving}&name={name})",
            emoji.id
        );
        // Two in a row need a space between their links.
        out = out.replace(&format!("{tag}<"), &format!("{link} <"));
        out = out.replace(&tag, &link);
    }
    out
}

/// A name that says nothing of the file but its kind: seven letters and
/// digits, then its extension.
#[cfg(feature = "discord")]
pub fn anonymous(name: &str) -> String {
    use rand::RngExt as _;
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    let mut hidden: String = (0..7)
        .map(|_| char::from(LETTERS[rng.random_range(0..LETTERS.len())]))
        .collect();
    // `archive.tar.gz` keeps both of its.
    let kind = match name.to_ascii_lowercase().rfind(".tar.") {
        Some(at) => name.get(at..),
        None => name
            .rfind('.')
            .filter(|at| *at > 0)
            .and_then(|at| name.get(at..)),
    };
    hidden.push_str(kind.unwrap_or_default());
    hidden
}

/// The messages `text` links to, each its server (or `@me`), channel and id,
/// at most three.
pub fn message_links(text: &str) -> Vec<(String, String, String)> {
    const HOSTS: [&str; 6] = [
        "https://discord.com/channels/",
        "https://ptb.discord.com/channels/",
        "https://canary.discord.com/channels/",
        "https://discordapp.com/channels/",
        "https://ptb.discordapp.com/channels/",
        "https://canary.discordapp.com/channels/",
    ];
    let id =
        |part: &str| (17..=20).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    let mut found = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '|'))
    {
        let Some(path) = HOSTS.iter().find_map(|host| word.strip_prefix(host)) else {
            continue;
        };
        let mut parts = path.split('/');
        let (Some(guild), Some(channel), Some(message)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let message: String = message.chars().take_while(char::is_ascii_digit).collect();
        if (guild == "@me" || id(guild)) && id(channel) && id(&message) {
            let link = (guild.to_owned(), channel.to_owned(), message);
            if !found.contains(&link) {
                found.push(link);
            }
        }
        if found.len() == 3 {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_in_backticks_becomes_a_timestamp() {
        let now = Local.with_ymd_and_hms(2026, 6, 10, 15, 0, 0).unwrap();
        let at = |day, hours, minutes| {
            let at = Local
                .with_ymd_and_hms(2026, 6, day, hours, minutes, 0)
                .unwrap();
            format!("<t:{}:t>", at.timestamp())
        };
        let said = |text| with_timestamps(text, now).into_owned();
        assert_eq!(
            said("see you at `10:30 PM`!"),
            format!("see you at {}!", at(10, 22, 30))
        );
        assert_eq!(
            said("`22:30` or `9:05am`"),
            format!("{} or {}", at(10, 22, 30), at(11, 9, 5))
        );
        assert_eq!(said("`12:15 am`"), at(11, 0, 15));
        for same in [
            "`25:00`",
            "`let x = 1`",
            "10:30 PM",
            "```\n10:30\n```",
            "`13:00 PM`",
            "a ` b",
        ] {
            assert_eq!(said(same), same);
        }
    }

    #[test]
    fn links_to_messages_are_found() {
        let text = "look https://discord.com/channels/1400000000000000100/1400000000000000102/1400000000000000999 \
                    and <https://ptb.discord.com/channels/@me/1400000000000000120/1400000000000000121>, \
                    not https://discord.com/channels/1400000000000000100/1400000000000000102";
        let found = message_links(text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].2, "1400000000000000999");
        assert_eq!(found[1].0, "@me");
    }

    #[cfg(feature = "discord")]
    #[test]
    fn a_hidden_name_keeps_its_kind() {
        let name = anonymous("holiday in Rome.jpeg");
        assert!(name.ends_with(".jpeg") && name.len() == 12 && !name.contains("Rome"));
        assert!(anonymous("notes.tar.gz").ends_with(".tar.gz"));
        assert_eq!(anonymous("README").len(), 7);
    }
}
