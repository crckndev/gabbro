//! The emoji tab, as Discord's: the search field with the skin tone chosen
//! and Add Emoji beside it; the rail of sections down its left; the grid, in
//! 48 px buttons under each section's heading, of the Discord account's
//! Favorites, its Frequently Used (or for a reaction the emoji it reacts with
//! most), each server's custom emoji (those this account may not use here
//! under a lock), then Discord's own emoji by category; the pointed emoji with
//! its names at the foot. A search lists the matches alone. A heading's press
//! folds its section; Alt and a click, or an emoji's menu, keeps it among the
//! favourites, as Discord's settings keep them.
//!
//! Only the tiles near the viewport are built, and only their pictures
//! made, each once, at the size it shows (40 px) from the Twemoji font's
//! PNGs; the tab holds them alone, and lets go of them with itself. The
//! custom emoji's pictures are the core's: those up to three screens ahead of
//! what shows are asked for, those in sight first, and the rest let go of
//! as the grid scrolls on, so a large account's emoji cost a few screens
//! of memory however far it goes; leaving the tab lets go of them all.

use std::{
    cell::{OnceCell, RefCell},
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

use iced::{
    Alignment, Element, Length, Rectangle, Size, Task,
    advanced::{graphics::text::cosmic_text, image::Handle},
    widget::{Space, button, column, container, mouse_area, row, stack},
};
use yapfast_core::{
    application::Action,
    application::Application,
    chat::{CustomEmoji, EmojiSet, Permission, SettingsSection},
    emoji as names,
    emoji::discord::{self, Known},
    i18n::{self, tr},
};

use super::{
    Event, Picker, Target, View,
    kit::{self, Grid, HEADING, INSET},
};
use crate::{
    app::Message,
    controls::lit_style,
    ctx::{Cx, Request},
    paint, pictures,
    pictures::Icon,
    widgets::Pic,
};

const CELL: f32 = 48.0;
/// Build two extra rows on either side. Picture prefetch reaches farther.
const ROW_MARGIN: f32 = 2.0 * CELL;
/// What shows the skin tone chosen.
const HANDS: &str = "\u{1F44F}";
const GLYPH: u32 = 40;
/// The room under a section's cells, and over a search's.
const UNDER: f32 = 12.0;
const OVER: f32 = 8.0;
/// Add Emoji's width, with the room before it.
const ADD: f32 = 102.0 + 12.0;
/// With this many sections before Unicode's, the rail has a shortcut to those.
const MANY: usize = 7;
/// How many screens in the direction of travel the custom emoji's pictures
/// are asked for ahead and kept: a scroll finds them come, and a row
/// further off lets go of its own.
const REACH: f32 = 3.0;

/// A category: its icon, what it's kept folded by, its heading and emoji.
struct Category {
    icon: Icon,
    id: &'static str,
    name: &'static str,
    emoji: Vec<Known>,
}

/// The icon Discord has for a category of its emoji.
fn category_icon(id: &str) -> Icon {
    match id {
        "people" => Icon::Smile,
        "nature" => Icon::Nature,
        "food" => Icon::Food,
        "activity" => Icon::Gamepad,
        "travel" => Icon::Bicycle,
        "objects" => Icon::Objects,
        "symbols" => Icon::Heart,
        _ => Icon::Flag,
    }
}

struct Catalog {
    categories: Vec<Category>,
    // Borrow the original PNGs from the embedded font. No decoded pixels
    // survive scrolling out of view.
    images: Box<[Glyph]>,
}

struct Glyph {
    key: &'static str,
    png: Option<&'static [u8]>,
}

impl Catalog {
    fn find(&self, key: &str) -> Option<&Glyph> {
        self.images
            .binary_search_by(|glyph| glyph.key.cmp(key))
            .ok()
            .map(|i| &self.images[i])
    }
}

fn catalog() -> &'static Catalog {
    use cosmic_text::skrifa::{
        FontRef, GlyphId,
        bitmap::{BitmapData, BitmapStrikes},
    };
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut fonts = iced::advanced::graphics::text::font_system()
            .write()
            .expect("font system");
        let system = fonts.raw();
        let font = FontRef::new(crate::TWEMOJI).expect("built-in Twemoji");
        let strike = BitmapStrikes::new(&font).get(0);
        let mut images = Vec::new();
        let mut include = |key: &'static str| {
            let Some(glyph) = paint::twemoji_glyph(system, key, 16.0) else {
                return false;
            };
            let png = strike.as_ref().and_then(|strike| {
                let bitmap = strike.get(GlyphId::new(u32::from(glyph.glyph_id)))?;
                if let BitmapData::Png(bytes) = bitmap.data {
                    Some(bytes)
                } else {
                    None
                }
            });
            images.push(Glyph { key, png });
            true
        };
        let categories = discord::categories()
            .iter()
            .map(|category| Category {
                icon: category_icon(category.id),
                id: category.id,
                name: category.name,
                emoji: category
                    .emoji
                    .iter()
                    .copied()
                    .filter(|known| include(known.glyph))
                    .collect(),
            })
            .collect();
        // This index lives for the process lifetime. Keep only the entries
        // themselves, without spare hash buckets or capacity.
        images.sort_unstable_by_key(|glyph| glyph.key);
        Catalog {
            categories,
            images: images.into_boxed_slice(),
        }
    })
}

fn shared_catalog() -> &'static [Category] {
    &catalog().categories
}

/// Whether Twemoji draws this sequence as a single glyph.
pub fn drawn(key: &str) -> bool {
    catalog().find(key).is_some()
}

#[test]
fn picker_png_matches_shaped_twemoji() {
    crate::tests::install_fonts();
    let catalog = catalog();
    assert!(catalog.images.iter().all(|glyph| glyph.png.is_some()));
    let mut fonts = iced::advanced::graphics::text::font_system()
        .write()
        .expect("font system");
    for key in ["😀", "🇦", "1️⃣", "👨‍👩‍👧", "❤️"] {
        let png = catalog.find(key).unwrap().png.expect("embedded PNG");
        for size in [36, 45, 54] {
            let direct = paint::emoji_png(png, size).unwrap();
            let shaped = paint::emoji(fonts.raw(), key, size).unwrap();
            assert!(direct.pixels == shaped.pixels, "{key} at {size}");
        }
    }
}

#[test]
fn moving_the_open_picker_between_monitors_replaces_unicode_pictures() {
    let (mut app, _folder) = crate::tests::preview();
    let id = app.shell.window.unwrap();
    let _ = app.update(Message::OpenPicker(
        Target::Composer,
        crate::picker::Tab::Emoji,
    ));
    for scale in [1.0, 1.25, 1.5, 1.0] {
        let _ = app.update(Message::Shell(crate::shell::Event::MonitorScaled(
            id,
            Some(scale),
        )));
        drop(app.view());
        let picker = app.win.picker.get().unwrap();
        let tab = picker.emoji_tab().unwrap();
        let pictures = tab.pictures.borrow();
        let sizes = [16, 32, GLYPH].map(|side| pictures::window_pixels(side, scale));
        assert!(pictures.keys().any(|(_, size)| *size == sizes[2]));
        assert!(pictures.keys().all(|(_, size)| sizes.contains(size)));
    }
}

#[test]
fn expired_emoji_work_skips_queued_glyphs() {
    crate::tests::install_fonts();
    let decoder = Decoder::start().unwrap();
    let (reply, done) = mpsc::channel();
    let png = catalog().find("😀").unwrap().png.unwrap();
    decoder
        .send
        .send(Job {
            items: vec![("😀", png, None)],
            size: GLYPH,
            deadline: Instant::now(),
            reply,
        })
        .unwrap();
    assert!(done.recv().unwrap()[0].2.is_none());
}

#[test]
fn standalone_regional_indicators_are_drawn() {
    crate::tests::install_fonts();
    for &(name, glyph) in names::regional_indicators() {
        assert!(drawn(glyph), "{name}");
    }
}

#[test]
fn nearly_all_of_discords_emoji_are_drawn() {
    crate::tests::install_fonts();
    let missing: Vec<_> = discord::categories()
        .iter()
        .flat_map(|category| &category.emoji)
        .filter(|known| !drawn(known.glyph))
        .map(Known::name)
        .collect();
    assert!(missing.len() < 40, "{}: {missing:?}", missing.len());
}

/// An emoji the grid shows.
#[derive(Clone, Debug)]
pub enum Face {
    Unicode(&'static str),
    Custom(CustomEmoji),
}

impl Face {
    /// Its key: the emoji, or a custom one's `name:id`.
    fn key(&self) -> String {
        match self {
            Self::Unicode(key) => (*key).to_owned(),
            Self::Custom(emoji) => names::custom_key(emoji),
        }
    }

    /// Its names between colons, as the foot says them.
    fn title(&self) -> String {
        match self {
            Self::Unicode(key) => {
                discord::find(key).map_or_else(|| names::title(key), Known::title)
            }
            Self::Custom(emoji) => emoji.text.clone(),
        }
    }
}

/// What a section's heading and rail button show.
pub enum Mark {
    Star,
    Clock,
    /// What Nitro would let this account use.
    Nitro,
    Category(Icon),
    /// A server's icon, by its address.
    Server(String),
    /// A server without one, by its name's letters.
    Letters(String),
}

impl Mark {
    fn server(name: &str, icon: Option<String>) -> Self {
        match icon {
            Some(url) => Self::Server(url),
            None => Self::Letters(crate::rail::server_initials(name)),
        }
    }

    /// Whether it's a server's, not an icon of a kind.
    fn place(&self) -> bool {
        matches!(self, Self::Server(_) | Self::Letters(_))
    }
}

pub enum Item {
    Heading(String),
    Cell {
        face: Face,
        usable: bool,
        favorite: bool,
        /// Which of `Emoji::places` it's from, for a server's own.
        from: Option<u16>,
    },
}

type Batch = Vec<(&'static str, &'static [u8], Option<Handle>)>;

struct Job {
    items: Batch,
    size: u32,
    deadline: Instant,
    reply: mpsc::Sender<Batch>,
}

/// Dropping the tab closes the channel and releases the worker.
struct Decoder {
    send: mpsc::SyncSender<Job>,
}

impl Decoder {
    fn start() -> Option<Self> {
        let (send, jobs) = mpsc::sync_channel::<Job>(1);
        std::thread::Builder::new()
            .name("picker-emoji".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    for (_, png, handle) in &mut job.items {
                        if Instant::now() >= job.deadline {
                            break;
                        }
                        *handle = paint::emoji_png(png, job.size).map(pictures::handle);
                    }
                    // A late result belongs only to the view that asked.
                    drop(job.reply.send(job.items));
                }
            })
            .ok()?;
        Some(Self { send })
    }
}

/// The tab's layout and the pictures it made.
#[derive(Default)]
pub struct Emoji {
    grid: Grid<Item, Mark>,
    /// The section each heading heads, by the heading's place.
    headings: HashMap<usize, usize>,
    /// The servers the emoji are from: each one's name and icon.
    places: Vec<(String, Mark)>,
    decoders: OnceCell<Vec<Decoder>>,
    pictures: RefCell<HashMap<(&'static str, u32), Handle>>,
    used: RefCell<HashSet<(&'static str, u32)>>,
    /// The animated custom emoji playing in the grid's cells, which go
    /// with the tab, before the heap is given back.
    players: crate::animated::Players,
    /// One past the last custom cell. Scrolling through the Unicode
    /// categories beyond it leaves the set of custom pictures unchanged.
    custom_end: usize,
    last_top: f32,
    upwards: bool,
    /// The layout and the tiles, from and to, whose custom emoji's
    /// pictures were last asked for and kept.
    reached: Option<(u64, usize, usize)>,
}

impl Emoji {
    /// Headings and cells are ordered by both top and bottom edge.
    /// Keep absolute tile indices for widget state, hover and clicks.
    fn range(&self, scroll: kit::Scroll, margin: f32) -> std::ops::Range<usize> {
        let tiles = &self.grid.tiles;
        let top = scroll.top - margin;
        let bottom = scroll.top + scroll.height + margin;
        let from = tiles.partition_point(|tile| tile.at.y + tile.at.height < top);
        let to = tiles.partition_point(|tile| tile.at.y <= bottom);
        from..to.max(from)
    }

    /// The grid's players.
    #[cfg(test)]
    pub fn players(&self) -> &crate::animated::Players {
        &self.players
    }

    pub fn section_top(&self, index: usize) -> Option<f32> {
        self.grid.sections.get(index).map(|section| section.top)
    }

    /// What the section at `index` is kept folded by, and where it starts.
    pub fn section_at(&self, index: usize) -> Option<(String, f32)> {
        let section = self.grid.sections.get(index)?;
        Some((section.id.clone(), section.top))
    }

    /// The servers' icons the rail and the foot show, all at once.
    pub fn pictures(&self) -> Vec<String> {
        self.places
            .iter()
            .filter_map(|(_, mark)| match mark {
                Mark::Server(url) => Some(url.clone()),
                _ => None,
            })
            .collect()
    }

    /// A fast wheel step can expose dozens of new PNGs. Split a large
    /// batch across at most three cores and do one part here.
    fn prepare(&self, visible: std::ops::Range<usize>, size: u32) {
        let mut pictures = self.pictures.borrow_mut();
        let mut missing = Vec::new();
        for tile in &self.grid.tiles[visible] {
            if let Item::Cell {
                face: Face::Unicode(key),
                ..
            } = &tile.item
                && !pictures.contains_key(&(*key, size))
                && let Some(png) = catalog().find(key).and_then(|glyph| glyph.png)
            {
                missing.push((*key, png, None));
            }
        }
        if missing.len() < 12 {
            return;
        }
        let helpers = self.decoders.get_or_init(|| {
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            (1..cores.min(3)).filter_map(|_| Decoder::start()).collect()
        });
        let batch = missing.len().div_ceil(helpers.len() + 1);
        // Both workers share one deadline. If a worker is busy or late,
        // picture() supplies its cells without waiting for a stale batch.
        let deadline = Instant::now() + Duration::from_millis(4);
        let (reply, done) = mpsc::channel();
        for helper in helpers {
            let items = missing.split_off(missing.len().saturating_sub(batch));
            drop(helper.send.try_send(Job {
                items,
                size,
                deadline,
                reply: reply.clone(),
            }));
        }
        drop(reply);
        for (_, png, handle) in &mut missing {
            *handle = paint::emoji_png(png, size).map(pictures::handle);
        }
        while let Ok(batch) = done.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            missing.extend(batch);
        }
        for (key, _, handle) in missing {
            if let Some(handle) = handle {
                pictures.insert((key, size), handle);
            }
        }
    }

    /// A Unicode emoji's picture at `size`, made once while it's in sight.
    fn picture(&self, key: &'static str, size: u32) -> Option<Handle> {
        self.used.borrow_mut().insert((key, size));
        if let Some(handle) = self.pictures.borrow().get(&(key, size)) {
            return Some(handle.clone());
        }
        let direct = catalog()
            .find(key)
            .and_then(|glyph| glyph.png)
            .and_then(|bytes| paint::emoji_png(bytes, size));
        let canvas = if let Some(canvas) = direct {
            canvas
        } else {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .expect("font system");
            paint::emoji(system.raw(), key, size)?
        };
        let handle = pictures::handle(canvas);
        self.pictures
            .borrow_mut()
            .insert((key, size), handle.clone());
        Some(handle)
    }
}

/// The account's favourite emoji, by the keys suggestions have.
pub fn favourite_keys(app: &Application) -> std::collections::HashSet<String> {
    let sets = app.chat_usable_emoji();
    let by_id: HashMap<&str, &CustomEmoji> = sets
        .iter()
        .flat_map(|set| &set.emoji)
        .map(|emoji| (emoji.id.as_str(), emoji))
        .collect();
    names::discord_keys(&app.state.discord_emojis.favorites, &by_id)
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

/// What the grid is built from.
struct Lists {
    query: String,
    favorites: Vec<(String, bool)>,
    frequent: Vec<(String, bool)>,
    sets: Vec<EmojiSet>,
    /// The skin tone chosen, and the sections folded.
    tone: u8,
    folded: Vec<String>,
}

impl Lists {
    fn signature(&self) -> u64 {
        let mut hasher = std::hash::DefaultHasher::new();
        self.query.hash(&mut hasher);
        self.favorites.hash(&mut hasher);
        self.frequent.hash(&mut hasher);
        (self.tone, &self.folded).hash(&mut hasher);
        for set in &self.sets {
            set.id.hash(&mut hasher);
            set.icon.hash(&mut hasher);
            for emoji in &set.emoji {
                (&emoji.id, emoji.usable).hash(&mut hasher);
            }
        }
        hasher.finish()
    }
}

impl Picker {
    /// The account's favourites and most used, and the servers' emoji, for
    /// the picker's target.
    fn emoji_lists(&self, app: &Application, layout: &crate::layout::Layout) -> Lists {
        let query = self.field.text().trim().trim_matches(':').to_lowercase();
        let room = match &self.target {
            Target::React(item, _) => app.state.room_of(item).map(String::as_str),
            _ => app.state.selected.as_deref(),
        };
        #[cfg_attr(
            not(feature = "plugins"),
            allow(unused_mut, reason = "only a plugin narrows the sets")
        )]
        // A message's emoji, typed or edited, are the composer's: with a
        // plugin that asked (FakeNitro), those this account can't use too.
        // A reaction, a status and a poll keep Discord's rule.
        let mut sets = match self.target {
            Target::Composer | Target::Edit => app.chat_emoji_sets_for(room),
            Target::React(..) | Target::Status(_) | Target::Poll(..) => app.emoji_sets_for(room),
        };
        #[cfg(feature = "plugins")]
        crate::plugin_slots::filter_emoji(&app.state, &mut sets, false);
        let (favorites, frequent) = if query.is_empty() {
            let by_id: HashMap<&str, &CustomEmoji> = sets
                .iter()
                .flat_map(|set| &set.emoji)
                .map(|emoji| (emoji.id.as_str(), emoji))
                .collect();
            let lists = &app.state.discord_emojis;
            let used = match self.target {
                Target::React(..) => &lists.reactions,
                Target::Composer | Target::Edit | Target::Status(_) | Target::Poll(..) => {
                    &lists.frequent
                }
            };
            let mut frequent = names::discord_keys(used, &by_id);
            for key in app.frequent_reactions_in(room, 16) {
                if !frequent.iter().any(|(known, _)| *known == key) {
                    frequent.push((key, true));
                }
            }
            (names::discord_keys(&lists.favorites, &by_id), frequent)
        } else {
            Default::default()
        };
        Lists {
            query,
            favorites,
            frequent,
            sets,
            tone: layout.emoji_tone,
            folded: layout.picker_folded.clone(),
        }
    }

    /// Lays the grid out again when what it shows changed.
    pub(super) fn build_emoji(&mut self, cx: &Cx<'_>) {
        let lists = self.emoji_lists(&cx.client.app, cx.layout);
        let signature = lists.signature();
        let picker = &mut *self;
        if picker.built == signature {
            return;
        }
        picker.built = signature;
        let width = picker.grid_width();
        let Some(tab) = &mut picker.emoji else {
            return;
        };
        let columns = (((width - INSET - kit::GUTTER) / CELL).floor() as usize).max(1);
        let Lists {
            query,
            favorites,
            frequent,
            sets,
            tone,
            folded,
        } = lists;
        let starred: HashSet<&str> = favorites.iter().map(|(key, _)| key.as_str()).collect();
        let places: Vec<(String, Mark)> = sets
            .iter()
            .map(|set| (set.server.clone(), Mark::server(&set.server, set.icon.clone())))
            .collect();
        let mut grid = Grid::default();
        let mut headings = HashMap::new();
        let mut top = if query.is_empty() { 0.0 } else { OVER };
        let mut custom_end = 0;
        type Cells = Vec<(Face, bool, Option<u16>)>;
        let mut section = |grid: &mut Grid<Item, Mark>,
                           heading: Option<(String, String, Mark)>,
                           cells: Cells| {
            if cells.is_empty() {
                return;
            }
            let start = top;
            let mut shut = false;
            if let Some((id, name, mark)) = heading {
                shut = folded.contains(&id);
                headings.insert(grid.tiles.len(), grid.sections.len());
                grid.place(
                    Rectangle::new(iced::Point::new(0.0, top), Size::new(width, HEADING)),
                    Item::Heading(name.clone()),
                );
                grid.sections.push(kit::Section {
                    top: start,
                    end: start,
                    mark,
                    name,
                    id,
                    folded: shut,
                });
                top += HEADING;
            }
            if !shut {
                let rows = cells.len().div_ceil(columns);
                for (index, (face, usable, from)) in cells.into_iter().enumerate() {
                    let (column, line) = (index % columns, index / columns);
                    if matches!(face, Face::Custom(_)) {
                        custom_end = grid.tiles.len() + 1;
                    }
                    let favorite = starred.contains(face.key().as_str());
                    grid.place(
                        Rectangle::new(
                            iced::Point::new(
                                INSET + column as f32 * CELL,
                                top + line as f32 * CELL,
                            ),
                            Size::new(CELL, CELL),
                        ),
                        Item::Cell {
                            face,
                            usable,
                            favorite,
                            from,
                        },
                    );
                }
                top += rows as f32 * CELL + UNDER;
            }
            if let Some(last) = grid.sections.last_mut()
                && last.top == start
            {
                last.end = top;
            }
        };
        let catalog = shared_catalog();
        let toned = |known: &Known| {
            if known.tones {
                discord::toned(known.glyph, tone)
            } else {
                known.glyph
            }
        };
        if !query.is_empty() {
            // Discord's order: named so, then so far, then with it in the name.
            let rank = |name: &str| {
                if name == query {
                    Some(0)
                } else if name.starts_with(&query) {
                    Some(1)
                } else {
                    name.contains(&query).then_some(2)
                }
            };
            let mut found: Vec<(u8, Face, bool, Option<u16>)> = Vec::new();
            for (place, set) in sets.into_iter().enumerate() {
                for emoji in set.emoji {
                    let name = emoji.text.trim_matches(':').to_lowercase();
                    if let Some(rank) = rank(&name) {
                        let usable = emoji.usable;
                        found.push((rank, Face::Custom(emoji), usable, u16::try_from(place).ok()));
                    }
                }
            }
            for known in catalog.iter().flat_map(|category| &category.emoji) {
                let best = known.names().filter_map(rank).min().or_else(|| {
                    emojis::get(known.glyph)
                        .is_some_and(|emoji| names::matches(emoji, &query))
                        .then_some(3)
                });
                if let Some(rank) = best {
                    found.push((rank, Face::Unicode(toned(known)), true, None));
                }
            }
            found.sort_by_key(|(rank, ..)| *rank);
            let (mine, locked): (Vec<_>, Vec<_>) =
                found.into_iter().partition(|(_, _, usable, _)| *usable);
            let cells = |found: Vec<(u8, Face, bool, Option<u16>)>| -> Cells {
                found
                    .into_iter()
                    .map(|(_, face, usable, from)| (face, usable, from))
                    .collect()
            };
            section(&mut grid, None, cells(mine));
            section(
                &mut grid,
                Some((
                    "PREMIUM_UPSELL".to_owned(),
                    tr("Available with Nitro").into(),
                    Mark::Nitro,
                )),
                cells(locked),
            );
        } else {
            let custom: HashMap<&str, (&CustomEmoji, Option<u16>)> = sets
                .iter()
                .enumerate()
                .flat_map(|(place, set)| {
                    let place = u16::try_from(place).ok();
                    set.emoji.iter().map(move |emoji| (emoji, place))
                })
                .map(|(emoji, place)| (emoji.id.as_str(), (emoji, place)))
                .collect();
            // A key of the account's lists as the grid shows it.
            let face = |key: &str| match key.rsplit_once(':') {
                Some((_, id)) => custom
                    .get(id)
                    .map(|(emoji, place)| (Face::Custom((*emoji).clone()), *place)),
                None => names::unicode_glyph(key).map(|glyph| (Face::Unicode(glyph), None)),
            };
            let listed = |list: &[(String, bool)]| -> Cells {
                list.iter()
                    .filter_map(|(key, usable)| {
                        let (face, place) = face(key)?;
                        Some((face, *usable, place))
                    })
                    .collect()
            };
            section(
                &mut grid,
                Some(("FAVORITES".to_owned(), tr("Favorites").into(), Mark::Star)),
                listed(&favorites),
            );
            section(
                &mut grid,
                Some(("RECENT".to_owned(), tr("Frequently Used").into(), Mark::Clock)),
                listed(&frequent),
            );
            drop(custom);
            for (place, set) in sets.into_iter().enumerate() {
                let mark = Mark::server(&set.server, set.icon);
                section(
                    &mut grid,
                    Some((set.id, set.server, mark)),
                    set.emoji
                        .into_iter()
                        .map(|emoji| {
                            let usable = emoji.usable;
                            (Face::Custom(emoji), usable, u16::try_from(place).ok())
                        })
                        .collect(),
                );
            }
            for category in catalog {
                section(
                    &mut grid,
                    Some((
                        category.id.to_owned(),
                        tr(category.name).into(),
                        Mark::Category(category.icon),
                    )),
                    category
                        .emoji
                        .iter()
                        .map(|known| (Face::Unicode(toned(known)), true, None))
                        .collect(),
                );
            }
        }
        grid.height = top;
        tab.custom_end = custom_end;
        // The first is the one the foot names until another is pointed at.
        picker.hover = grid
            .tiles
            .iter()
            .position(|tile| matches!(tile.item, Item::Cell { .. }));
        tab.grid = grid;
        tab.headings = headings;
        tab.places = places;
    }

    pub(super) fn emoji_search(&mut self, _text: String, cx: &mut Cx<'_>) -> Task<Message> {
        self.build_emoji(cx);
        let task = self.scroll_grid(0.0);
        self.emoji_reach(cx);
        task
    }

    /// The custom emoji's pictures within [`REACH`] screens of what the
    /// grid shows: those missing are asked for, the nearest first and
    /// those in sight before all, ahead of what was asked for before; the
    /// others the picker had go, with those the rail shows kept. Only when
    /// the tiles within reach changed, so a scroll within a row asks
    /// nothing.
    pub(super) fn emoji_reach(&mut self, cx: &mut Cx<'_>) {
        let (scroll, built) = (self.scroll, self.built);
        let Some(tab) = &mut self.emoji else {
            return;
        };
        let (top, bottom) = (scroll.top, scroll.top + scroll.height);
        // Keep the full prefetch distance ahead. One screen behind covers
        // small reversals without holding another two screens of bitmaps.
        if top < CELL {
            tab.upwards = false;
            tab.last_top = top;
        } else if (top - tab.last_top).abs() >= CELL || tab.reached.is_none() {
            tab.upwards = top < tab.last_top;
            tab.last_top = top;
        }
        let mut ahead = scroll;
        let extra = (REACH - 1.0) * scroll.height;
        if tab.upwards {
            ahead.top -= extra;
        }
        ahead.height += extra;
        let range = tab.range(ahead, scroll.height);
        let range = range.start.min(tab.custom_end)..range.end.min(tab.custom_end);
        let reached = (built, range.start, range.end);
        if tab.reached == Some(reached) {
            return;
        }
        tab.reached = Some(reached);
        let mut keep = Vec::with_capacity(range.len());
        let mut missing = Vec::new();
        for tile in &tab.grid.tiles[range] {
            let Item::Cell {
                face: Face::Custom(emoji),
                ..
            } = &tile.item
            else {
                continue;
            };
            let url = &emoji.picture;
            if url.is_empty() {
                continue;
            }
            if !cx.state().pictures.contains_key(url) && !cx.client.app.picture_requested(url) {
                let away = (top - tile.at.y - tile.at.height)
                    .max(tile.at.y - bottom)
                    .max(0.0);
                missing.push((away, url));
            }
            keep.push(url.clone());
        }
        // pictures_shown includes the rail. An empty keep list signals
        // closure, so include the rail explicitly when only Unicode shows.
        if keep.is_empty() {
            keep = tab.pictures();
        }
        // Only new requests need sorting. Keep visible tiles in grid order.
        missing.sort_by(|a, b| a.0.total_cmp(&b.0));
        let missing = missing.into_iter().map(|(_, url)| url.clone()).collect();
        cx.request(Request::KeepEmoji {
            near: keep,
            first: missing,
        });
    }

    fn emoji_cell(&self, index: usize) -> Option<(&Face, bool)> {
        let tab = self.emoji.as_ref()?;
        match &tab.grid.tiles.get(index)?.item {
            Item::Cell { face, usable, .. } => Some((face, *usable)),
            Item::Heading(_) => None,
        }
    }

    pub(super) fn emoji_pick(&self, index: usize, cx: &mut Cx<'_>) -> Task<Message> {
        match self.emoji_cell(index) {
            Some((face, true)) => {
                let key = face.key();
                // Alt and a click keeps it among the favourites.
                if cx.modifiers.alt() {
                    self.emoji_star(index, cx);
                    cx.touch();
                    return Task::none();
                }
                // Shift and a click keeps the picker open for another, as
                // in Discord's client, wherever more than one can go.
                let many = matches!(
                    self.target,
                    Target::Composer | Target::Edit | Target::React(..)
                );
                if cx.modifiers.shift() && many {
                    cx.request(Request::PlaceEmoji {
                        target: self.target.clone(),
                        key,
                    });
                    return Task::none();
                }
                self.place_emoji(key, cx)
            }
            _ => Task::none(),
        }
    }

    /// Enter picks the emoji the foot names.
    pub(super) fn emoji_first(&self, cx: &mut Cx<'_>) -> Task<Message> {
        match self.hover {
            Some(index) => self.emoji_pick(index, cx),
            None => Task::none(),
        }
    }

    /// The emoji a row up or down from the one the foot names, brought into
    /// sight.
    pub(super) fn emoji_step(&mut self, by: i32, cx: &mut Cx<'_>) -> Task<Message> {
        let (scroll, from) = (self.scroll, self.hover);
        let Some(tab) = &self.emoji else {
            return Task::none();
        };
        let tiles = &tab.grid.tiles;
        let Some(at) = from.and_then(|index| tiles.get(index)).map(|tile| tile.at) else {
            return Task::none();
        };
        let cell = |tile: &kit::Tile<Item>| matches!(tile.item, Item::Cell { .. });
        // The next row's own top, then the emoji of it nearest across.
        let row = if by > 0 {
            tiles
                .iter()
                .find(|tile| cell(tile) && tile.at.y > at.y)
                .map(|tile| tile.at.y)
        } else {
            tiles
                .iter()
                .rev()
                .find(|tile| cell(tile) && tile.at.y < at.y)
                .map(|tile| tile.at.y)
        };
        let Some(row) = row else {
            return Task::none();
        };
        let next = tiles
            .iter()
            .enumerate()
            .filter(|(_, tile)| cell(tile) && tile.at.y == row)
            .min_by(|(_, a), (_, b)| (a.at.x - at.x).abs().total_cmp(&(b.at.x - at.x).abs()))
            .map(|(index, _)| index);
        self.hover = next;
        cx.touch();
        // Clear of the heading stuck at the top.
        let top = if row < scroll.top + HEADING {
            row - HEADING
        } else if row + CELL > scroll.top + scroll.height {
            row + CELL - scroll.height
        } else {
            return Task::none();
        };
        let task = self.scroll_grid(top.max(0.0));
        self.emoji_reach(cx);
        task
    }

    /// Whether the emoji at `index` is a favourite; none for what isn't one.
    pub(super) fn emoji_starred(&self, index: usize) -> Option<bool> {
        match &self.emoji.as_ref()?.grid.tiles.get(index)?.item {
            Item::Cell { favorite, .. } => Some(*favorite),
            Item::Heading(_) => None,
        }
    }

    /// The star keeps the emoji among the Discord account's favourites, or
    /// lets it go.
    pub(super) fn emoji_star(&self, index: usize, cx: &mut Cx<'_>) {
        let Some(name) = self
            .emoji_cell(index)
            .and_then(|(face, _)| names::discord_name(&face.key()))
        else {
            return;
        };
        cx.dispatch(Action::FavoriteEmoji(name));
    }
}

impl<'a> View<'a> {
    /// An emoji as the grid, rail or foot draws it, `size` across.
    fn face_view(
        &self,
        tab: &Emoji,
        face: &Face,
        side: f32,
        size: u32,
        opacity: f32,
    ) -> Element<'a, Message> {
        let handle = match face {
            Face::Unicode(key) => tab.picture(key, self.cx.pixels(size)),
            Face::Custom(emoji) => self.cx.picture(&emoji.picture, size, size, false),
        };
        match handle {
            Some(handle) => Pic::square(handle, size as f32)
                .opacity(opacity)
                .boxed(side)
                .into(),
            None => Space::new().width(side).height(side).into(),
        }
    }

    /// A section's mark, `side` across, an icon in `ink`.
    fn emoji_mark(self, mark: &Mark, side: u32, ink: iced::Color) -> Element<'a, Message> {
        let look = self.cx.look;
        match mark {
            Mark::Star => look.glyph(Icon::StarFilled, side, ink).into(),
            Mark::Clock => look.glyph(Icon::Clock, side, ink).into(),
            Mark::Nitro => look.glyph(Icon::NitroWheel, side, ink).into(),
            Mark::Category(icon) => look.glyph(*icon, side, ink).into(),
            Mark::Server(url) => self.place_icon(url, side),
            Mark::Letters(letters) => kit::letters(letters, side as f32, look.theme),
        }
    }

    /// A server's icon, `side` across, with the corners its size has.
    pub(super) fn place_icon(self, url: &str, side: u32) -> Element<'a, Message> {
        let across = side as f32;
        match self.cx.picture(url, side, side, true) {
            Some(handle) => Pic::square(handle, across)
                .radius(across * 0.3)
                .into(),
            None => kit::letters("", across, self.cx.look.theme),
        }
    }

    /// The bar over the grid: the search, the skin tone chosen, and Add Emoji
    /// where this account may.
    fn emoji_header(self, picker: &'a Picker, tab: &Emoji) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        // What's pointed at gives its name for the field's words, as Discord's
        // does.
        let words = picker
            .hover
            .filter(|_| picker.pointed)
            .and_then(|index| match &tab.grid.tiles.get(index)?.item {
                Item::Cell { face, .. } => Some(face.title()),
                Item::Heading(_) => None,
            })
            .unwrap_or_else(|| {
                match picker.target {
                    Target::React(..) => tr("Find the perfect reaction"),
                    _ => tr("Find the perfect emoji"),
                }
                .to_owned()
            });
        let tone = self.cx.layout.emoji_tone;
        let hands = |tone: u8| {
            let face = Face::Unicode(discord::toned(HANDS, tone));
            self.face_view(tab, &face, 24.0, 24, 1.0)
        };
        let button = button(container(hands(tone)).center(38))
            .padding(0)
            .width(38)
            .height(38)
            .on_press(Message::Picker(Event::Tones))
            .style(|_, _| button::Style::default());
        let mut line = row![
            kit::search_field(&picker.field, words, look),
            container(button).height(40).align_y(Alignment::Center)
        ]
        .spacing(12);
        if self.adds_emoji(picker) {
            line = line.push(
                crate::controls::action(
                    theme,
                    tr("Add Emoji"),
                    crate::controls::Kind::Plain,
                    Some(Message::Picker(Event::Add(SettingsSection::Emoji))),
                )
                .height(40.0),
            );
        }
        kit::header(line, 40.0, !picker.tabs, theme)
    }

    /// Whether this account may add emoji to the open server, or its stickers.
    pub(super) fn adds(self) -> bool {
        let server = self
            .cx
            .state
            .selected_room()
            .and_then(|room| yapfast_core::discord::parse_room(&room.id))
            .map(|(guild, _)| yapfast_core::discord::server_id(guild));
        server.is_some_and(|server| {
            let app = self.cx.app;
            app.may(&server, Permission::CreateExpressions)
                || app.may(&server, Permission::ManageExpressions)
        })
    }

    fn adds_emoji(self, picker: &Picker) -> bool {
        !matches!(picker.target, Target::Status(_)) && self.adds()
    }

    /// The skin tones to choose from, over their button.
    fn emoji_tones(self, tab: &Emoji) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let (ground, line, wash) = (theme.menu, theme.border_subtle(), theme.hover);
        let mut tones = column![];
        for tone in 0..discord::TONES.len() as u8 {
            let face = Face::Unicode(discord::toned(HANDS, tone));
            tones = tones.push(
                button(container(self.face_view(tab, &face, 24.0, 24, 1.0)).center(38))
                    .padding(0)
                    .width(38)
                    .height(38)
                    .on_press(Message::Picker(Event::Tone(tone)))
                    .style(lit_style(None, wash, 0.0)),
            );
        }
        container(tones)
            .padding(1)
            .style(move |_| container::Style {
                background: Some(ground.into()),
                border: crate::style::edge(line, 4),
                ..Default::default()
            })
            .into()
    }

    pub(super) fn emoji_view(self, picker: &'a Picker) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let Some(tab) = &picker.emoji else {
            return Space::new().into();
        };
        tab.used.borrow_mut().clear();
        tab.players.begin();
        let searching = !picker.field.text().trim().is_empty();
        let sections = &tab.grid.sections;
        let current = tab.grid.current(picker.scroll);
        // A search leaves the rail as it was: of the lists it stands in for.
        let shown = if searching { &[][..] } else { &sections[..] };
        let marks = shown.iter().enumerate().map(|(index, section)| {
            let ink = kit::rail_ink(
                theme,
                current == Some(index),
                picker.rail_hover == Some(index),
            );
            let place = section.mark.place();
            let next = shown.get(index + 1);
            kit::Mark {
                face: self.emoji_mark(&section.mark, if place { 32 } else { 24 }, ink),
                icon: !place,
                gap: if place || section.id == "RECENT" { 8.0 } else { 2.0 },
                line: place && next.is_some_and(|next| !next.mark.place()),
            }
        });
        let unicode = shown
            .iter()
            .position(|section| matches!(section.mark, Mark::Category(_)));
        let shortcut = unicode.filter(|index| *index >= MANY && current < Some(*index));
        let rail = kit::rail(
            marks,
            current,
            picker.rail_hover,
            shortcut.map(|index| kit::rail_shortcut(index, look)),
            picker.tab,
            theme,
        );
        let chosen = theme.grey(0x33, 0x3d);
        let heading = |index: usize| {
            sections.get(index).map(|section| {
                let mark = self.emoji_mark(&section.mark, 16, theme.text);
                kit::heading(Some(mark), &section.name, section.folded, index, look)
            })
        };
        let visible = tab.range(picker.scroll, ROW_MARGIN);
        tab.prepare(visible.clone(), self.cx.pixels(GLYPH));
        let tiles = visible.map(|index| (index, &tab.grid.tiles[index]));
        let rows = tab
            .grid
            .rows_for(tiles, picker.built, |index, item, _| match item {
                Item::Heading(_) => tab
                    .headings
                    .get(&index)
                    .and_then(|section| heading(*section))
                    .unwrap_or_else(|| Space::new().into()),
                Item::Cell { face, usable, .. } => {
                    // An animated custom emoji plays in its cell, locked or
                    // not; the foot shows its still.
                    let playing = match face {
                        Face::Custom(emoji) => {
                            self.cx.playing_emoji(&emoji.picture, GLYPH, &tab.players)
                        }
                        Face::Unicode(_) => None,
                    };
                    let shown = match playing {
                        Some(playing) => container(playing).center(CELL).into(),
                        None => self.face_view(tab, face, CELL, GLYPH, 1.0),
                    };
                    let mut layers = stack![shown];
                    if !usable {
                        let veil = iced::Color::from_rgba8(0, 0, 0, 0.6);
                        layers = layers.push(
                            container(
                                container(look.glyph(Icon::Lock, 16, theme.text))
                                    .center(GLYPH)
                                    .style(move |_| crate::style::rounded(veil, 2)),
                            )
                            .center(CELL),
                        );
                    }
                    let lit = (picker.hover == Some(index)).then_some(chosen);
                    let cell = button(layers)
                        .padding(0)
                        .width(CELL)
                        .height(CELL)
                        .on_press(Message::Picker(Event::Pick(index)))
                        .style(move |_, _| button::Style {
                            background: lit.map(Into::into),
                            border: crate::style::round(4),
                            ..Default::default()
                        });
                    mouse_area(cell)
                        .on_enter(Message::Picker(Event::Hover(index)))
                        .on_exit(Message::Picker(Event::Left(index)))
                        .on_right_press(Message::Picker(Event::Menu(index)))
                        .into()
                }
            });
        let grid: Element<'a, Message> = if tab.grid.tiles.is_empty() {
            kit::note(tr("No emoji match your search").into(), theme)
        } else {
            let grid = kit::grid(rows, true, theme);
            match current.and_then(|index| Some((&sections[index], heading(index)?))) {
                Some((section, heading)) => kit::stuck(
                    grid,
                    section,
                    picker.scroll,
                    picker.grid_width() - kit::GUTTER,
                    heading,
                ),
                None => grid,
            }
        };
        // The emoji pointed at, larger, with its names and where it's from.
        let pointed = picker
            .hover
            .and_then(|index| match &tab.grid.tiles.get(index)?.item {
                Item::Cell {
                    face,
                    favorite,
                    from,
                    ..
                } => Some((face, *favorite, *from)),
                Item::Heading(_) => None,
            });
        let foot = pointed.map(|(face, favorite, from)| {
            let from = from.and_then(|place| {
                let (name, mark) = tab.places.get(usize::from(place))?;
                Some((name.clone(), self.emoji_mark(mark, 32, theme.text)))
            });
            kit::foot(
                self.face_view(tab, face, 28.0, 28, 1.0),
                face.title(),
                favorite,
                from,
                look,
            )
        });
        let header = self.emoji_header(picker, tab);
        let tones = picker.tones.then(|| self.emoji_tones(tab));
        let view = column![
            header,
            row![rail, column![grid].push(foot).height(Length::Fill)].height(Length::Fill),
        ]
        .height(Length::Fill);
        // The tones open over their button, its corner a pixel inside theirs.
        let view: Element<'a, Message> = match tones {
            Some(tones) => {
                let add = if self.adds_emoji(picker) { ADD } else { 0.0 };
                stack![
                    view,
                    container(tones)
                        .width(Length::Fill)
                        .align_x(Alignment::End)
                        .padding(iced::Padding {
                            right: 16.0 + add - 1.0,
                            ..iced::Padding::ZERO
                        })
                ]
                .into()
            }
            None => view.into(),
        };
        // Pictures of tiles no longer built go, and their players.
        tab.players.end();
        let used = tab.used.borrow();
        tab.pictures
            .borrow_mut()
            .retain(|key, _| used.contains(key));
        view
    }
}

#[test]
fn emoji_range_keeps_whole_rows_and_absolute_indices_across_headings() {
    let mut tab = Emoji::default();
    for _ in 0..3 {
        let y = tab.grid.height;
        tab.grid.place(
            Rectangle::new(iced::Point::new(0.0, y), Size::new(2.0 * CELL, HEADING)),
            Item::Heading(String::new()),
        );
        for row in 0..8 {
            for x in [0.0, CELL] {
                tab.grid.place(
                    Rectangle::new(
                        iced::Point::new(x, y + HEADING + row as f32 * CELL),
                        Size::new(CELL, CELL),
                    ),
                    Item::Cell {
                        face: Face::Unicode("😀"),
                        usable: true,
                        favorite: false,
                        from: None,
                    },
                );
            }
        }
    }
    for top in [
        0.0,
        HEADING,
        413.5,
        2.0 * (HEADING + 8.0 * CELL),
        tab.grid.height + 500.0,
    ] {
        let scroll = kit::Scroll { top, height: 224.0 };
        for margin in [ROW_MARGIN, REACH * scroll.height] {
            let expected = tab
                .grid
                .tiles
                .iter()
                .enumerate()
                .filter_map(|(index, tile)| {
                    (tile.at.y + tile.at.height >= top - margin
                        && tile.at.y <= top + scroll.height + margin)
                        .then_some(index)
                });
            assert!(tab.range(scroll, margin).eq(expected));
        }
    }
}
