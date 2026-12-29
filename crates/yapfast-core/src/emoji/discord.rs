//! Discord's own emoji, by its picker's categories and in its picker's
//! order, each by its names: `assets/discord-emoji.txt`, as its client has
//! them. A line that starts with `#` heads a category; another is an emoji,
//! its names apart by spaces, and `d` or `m` if it comes in skin tones.

use std::sync::OnceLock;

use crate::i18n::later;

/// An emoji of Discord's list.
#[derive(Clone, Copy, Debug)]
pub struct Known {
    pub glyph: &'static str,
    /// Its names, the one it goes by first, apart by spaces.
    names: &'static str,
    /// Whether it comes in skin tones.
    pub tones: bool,
}

impl Known {
    pub fn names(&self) -> impl Iterator<Item = &'static str> + use<> {
        self.names.split(' ')
    }

    /// The name it goes by.
    pub fn name(&self) -> &'static str {
        self.names().next().unwrap_or(self.names)
    }

    /// All its names as Discord shows them, `:laughing: :satisfied:`.
    pub fn title(&self) -> String {
        let mut title = String::with_capacity(self.names.len() + 8);
        for name in self.names() {
            if !title.is_empty() {
                title.push(' ');
            }
            title.push(':');
            title.push_str(name);
            title.push(':');
        }
        title
    }
}

/// A category of the picker's.
pub struct Category {
    /// Discord's name of it, by which what's folded is kept.
    pub id: &'static str,
    /// Its heading, in English, for the window to translate.
    pub name: &'static str,
    pub emoji: Vec<Known>,
}

/// The categories, in order.
pub fn categories() -> &'static [Category] {
    static ALL: OnceLock<Vec<Category>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<Category> = Vec::with_capacity(8);
        for line in include_str!("../../assets/discord-emoji.txt").lines() {
            // The emoji # stands for is `#️⃣`, never a bare one.
            if let Some(id) = line.strip_prefix('#').filter(|id| id.is_ascii()) {
                all.push(Category {
                    id,
                    name: heading(id),
                    emoji: Vec::new(),
                });
                continue;
            }
            let mut parts = line.split('\t');
            if let (Some(glyph), Some(names), Some(category)) =
                (parts.next(), parts.next(), all.last_mut())
            {
                category.emoji.push(Known {
                    glyph,
                    names,
                    tones: parts.next().is_some(),
                });
            }
        }
        for category in &mut all {
            category.emoji.shrink_to_fit();
        }
        all
    })
}

fn heading(id: &str) -> &'static str {
    match id {
        "people" => later("People"),
        "nature" => later("Nature"),
        "food" => later("Food"),
        "activity" => later("Activities"),
        "travel" => later("Travel"),
        "objects" => later("Objects"),
        "symbols" => later("Symbols"),
        _ => later("Flags"),
    }
}

/// Discord's emoji for `key`, whatever its skin tone.
pub fn find(key: &str) -> Option<&'static Known> {
    let plain = |text: &'static str| text.chars().filter(|point| !loose(*point));
    categories()
        .iter()
        .flat_map(|category| &category.emoji)
        .find(|known| plain(known.glyph).eq(key.chars().filter(|point| !loose(*point))))
}

/// What two ways of writing one emoji differ in: its picture's mark, and a
/// skin tone.
fn loose(point: char) -> bool {
    matches!(point, '\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}')
}

/// The skin tones, none first, as the picker keeps the one chosen.
pub const TONES: [emojis::SkinTone; 6] = [
    emojis::SkinTone::Default,
    emojis::SkinTone::Light,
    emojis::SkinTone::MediumLight,
    emojis::SkinTone::Medium,
    emojis::SkinTone::MediumDark,
    emojis::SkinTone::Dark,
];

/// `glyph` in the skin tone chosen, if it comes in it.
pub fn toned(glyph: &'static str, tone: u8) -> &'static str {
    let Some(tone) = TONES.get(usize::from(tone)).filter(|_| tone > 0) else {
        return glyph;
    };
    emojis::get(glyph)
        .and_then(|emoji| emoji.with_skin_tone(*tone))
        .map_or(glyph, emojis::Emoji::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discords_list_is_whole_and_in_its_order() {
        let all = categories();
        let ids: Vec<_> = all.iter().map(|category| category.id).collect();
        assert_eq!(
            ids,
            [
                "people", "nature", "food", "activity", "travel", "objects", "symbols", "flags"
            ]
        );
        assert_eq!(
            all.iter().map(|category| category.emoji.len()).sum::<usize>(),
            1940
        );
        assert_eq!(all[0].emoji[0].name(), "grinning");
        assert_eq!(find("😆").unwrap().title(), ":laughing: :satisfied:");
    }

    #[test]
    fn an_emoji_is_found_in_any_tone_and_shown_in_the_one_chosen() {
        assert_eq!(find("👍🏽").unwrap().name(), "thumbsup");
        assert_eq!(find("❤").unwrap().glyph, find("❤️").unwrap().glyph);
        assert_eq!(toned("👍", 3), "👍🏽");
        assert_eq!(toned("👍", 0), "👍");
        assert_eq!(toned("🔥", 3), "🔥");
    }
}
