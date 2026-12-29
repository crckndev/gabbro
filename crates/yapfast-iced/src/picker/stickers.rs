//! The Stickers tab, as Discord's: the search field; the rail of collections
//! (Favorites, Frequently Used, every server's own stickers, the open
//! server's first, then Discord's default packs); the grid of 98 px tiles in
//! columns under each collection's heading, which folds it, those this
//! account may not send here dark under a lock, and Add Sticker after the
//! open server's where it may; the pointed sticker's name at the foot, and
//! where it's from. A click sends a sticker as a message of its own; its menu
//! keeps it among the favourites. Only nearby pictures and covers in reach on
//! the rail are asked of the core.

use std::hash::{Hash, Hasher};

use iced::{
    Alignment, Element, Length, Rectangle, Size, Task,
    widget::{Space, button, column, container, mouse_area, row, stack, text},
};
use yapfast_core::{
    application::{Action, StickerPicture},
    chat::SettingsSection,
};

use super::{
    Event, Picker, View,
    kit::{self, Grid, HEADING, INSET},
};
use crate::{
    app::Message,
    ctx::Cx,
    media::{Fit, Shot},
    pictures::Icon,
};
use yapfast_core::i18n::tr;

/// A tile's side with its picture a pixel in, the gap between them, and the
/// room under a row, as Discord's picker has them.
const TILE: f32 = 98.0;
const PICTURE: f32 = 96.0;
const GAP: f32 = 13.0;
const UNDER: f32 = 12.0;
/// The room over a search's.
const OVER: f32 = 8.0;

/// What a collection's heading and rail button show.
pub enum Mark {
    Star,
    Clock,
    /// A server's icon, by its address, or its name's letters.
    Server(String),
    Letters(String),
    /// A pack's first sticker's picture, by its address.
    Sticker(String),
}

pub enum Item {
    Heading(String),
    Sticker {
        id: String,
        name: String,
        picture: String,
        usable: bool,
        favorite: bool,
        /// Which of `Stickers::places` it's from.
        from: Option<u16>,
    },
    /// Add Sticker, after the open server's.
    Add,
}

#[derive(Default)]
pub struct Stickers {
    grid: Grid<Item, Mark>,
    /// The section each heading heads, by the heading's place.
    headings: std::collections::HashMap<usize, usize>,
    /// The servers and packs the stickers are from: each one's name and mark.
    places: Vec<(String, Mark)>,
    /// The pictures last asked for.
    previews: kit::Previews,
    pub(super) rail: kit::Scroll,
    requested_covers: std::ops::Range<usize>,
}

impl Stickers {
    pub fn section_top(&self, index: usize) -> Option<f32> {
        self.grid.sections.get(index).map(|section| section.top)
    }

    /// What the collection at `index` is kept folded by, and where it starts.
    pub fn section_at(&self, index: usize) -> Option<(String, f32)> {
        let section = self.grid.sections.get(index)?;
        Some((section.id.clone(), section.top))
    }

    /// The servers' icons the rail and headings show, from the app's
    /// pictures.
    pub fn icons(&self) -> Vec<String> {
        self.places
            .iter()
            .filter_map(|(_, mark)| match mark {
                Mark::Server(url) => Some(url.clone()),
                _ => None,
            })
            .collect()
    }
}

impl Picker {
    pub(super) fn build_stickers(&mut self, cx: &Cx<'_>) {
        let state = cx.state();
        let picker_state = &state.stickers;
        let nitro = cx.client.app.discord_nitro();
        let listed = picker_state.listed(nitro);
        let here = state
            .selected_room()
            .and_then(|room| yapfast_core::discord::parse_room(&room.id))
            .map(|(guild, _)| guild.to_owned());
        let adds = here.as_ref().is_some_and(|guild| {
            let server = yapfast_core::discord::server_id(guild);
            let app = &cx.client.app;
            app.may(&server, yapfast_core::chat::Permission::CreateExpressions)
                || app.may(&server, yapfast_core::chat::Permission::ManageExpressions)
        });
        let folded = &cx.layout.picker_folded;
        let mut hasher = std::hash::DefaultHasher::new();
        (&picker_state.query, folded, adds).hash(&mut hasher);
        for collection in &listed {
            (collection.id, collection.name).hash(&mut hasher);
            for (sticker, usable) in &collection.stickers {
                (&sticker.id, usable).hash(&mut hasher);
            }
        }
        for id in &picker_state.discord_favorites {
            id.hash(&mut hasher);
        }
        for sticker in &picker_state.favorites {
            sticker.id.hash(&mut hasher);
        }
        let signature = hasher.finish();
        let picker = &mut *self;
        if picker.built == signature {
            return;
        }
        picker.built = signature;
        let width = picker.grid_width();
        let Some(tab) = &mut picker.stickers else {
            return;
        };
        // Discord's columns: as many as fit 8 px in and clear of the scroll
        // bar, spread over what's left.
        let room = width - INSET - kit::GUTTER;
        let columns = (((room + GAP) / (TILE + GAP)).floor() as usize).max(1);
        let gap = if columns > 1 {
            ((room - columns as f32 * TILE) / (columns - 1) as f32).floor()
        } else {
            0.0
        };
        let mut grid = Grid::default();
        let mut headings = std::collections::HashMap::new();
        let mark_of = |id: &str, name: &str, cover: &str, first: &str| {
            let server = yapfast_core::discord::server_id(id);
            match state.servers.iter().find(|known| known.id == server) {
                Some(server) => match &server.icon {
                    Some(url) => Mark::Server(url.clone()),
                    None => Mark::Letters(crate::rail::server_initials(name)),
                },
                // A pack shows its cover sticker, as Discord's rail does.
                None => Mark::Sticker(if cover.is_empty() { first } else { cover }.to_owned()),
            }
        };
        // Each server's and pack's stickers, for where one is from.
        let mut places: Vec<(String, Mark)> = Vec::new();
        let mut from: std::collections::HashMap<&str, u16> = std::collections::HashMap::new();
        let packs = picker_state.packs.iter().map(|pack| {
            let cover = pack
                .stickers
                .iter()
                .find(|sticker| sticker.id == pack.cover)
                .map_or("", |sticker| sticker.picture.as_str());
            (&pack.id, &pack.name, cover, &pack.stickers)
        });
        for (id, name, cover, stickers) in picker_state
            .servers
            .iter()
            .map(|server| (&server.id, &server.name, "", &server.stickers))
            .chain(packs)
        {
            let first = stickers
                .first()
                .map_or("", |sticker| sticker.picture.as_str());
            let Ok(place) = u16::try_from(places.len()) else {
                break;
            };
            places.push((name.clone(), mark_of(id, name, cover, first)));
            from.extend(
                stickers
                    .iter()
                    .map(|sticker| (sticker.id.as_str(), place)),
            );
        }
        let mut top = if picker_state.query.trim().is_empty() {
            0.0
        } else {
            OVER
        };
        for collection in listed {
            let start = top;
            let results = collection.id == yapfast_core::application::SEARCH_RESULTS;
            let shut = !results && folded.iter().any(|id| id == collection.id);
            let mark = match collection.id {
                "favorites" => Mark::Star,
                "frequent" => Mark::Clock,
                id => {
                    let picture = |id: &str| {
                        collection
                            .stickers
                            .iter()
                            .find(|(sticker, _)| sticker.id == id)
                            .map_or("", |(sticker, _)| sticker.picture.as_str())
                    };
                    let first = collection
                        .stickers
                        .first()
                        .map_or("", |(sticker, _)| sticker.picture.as_str());
                    mark_of(id, collection.name, picture(collection.cover), first)
                }
            };
            // A search's matches list under no heading, as the emoji's do.
            if !results {
                headings.insert(grid.tiles.len(), grid.sections.len());
                grid.place(
                    Rectangle::new(iced::Point::new(0.0, top), Size::new(width, HEADING)),
                    Item::Heading(collection.name.to_owned()),
                );
                top += HEADING;
            }
            if !shut {
                let own = here.as_deref() == Some(collection.id);
                let count = collection.stickers.len() + usize::from(own && adds);
                let tiles = collection
                    .stickers
                    .iter()
                    .map(|(sticker, usable)| Item::Sticker {
                        id: sticker.id.clone(),
                        name: sticker.name.clone(),
                        picture: sticker.picture.clone(),
                        usable: *usable,
                        favorite: picker_state.is_favorite_sticker(&sticker.id),
                        from: from.get(sticker.id.as_str()).copied(),
                    })
                    .chain((own && adds).then_some(Item::Add));
                for (index, item) in tiles.enumerate() {
                    let (column, line) = (index % columns, index / columns);
                    grid.place(
                        Rectangle::new(
                            iced::Point::new(
                                INSET + column as f32 * (TILE + gap),
                                top + line as f32 * (TILE + UNDER),
                            ),
                            Size::new(TILE, TILE),
                        ),
                        item,
                    );
                }
                top += count.div_ceil(columns) as f32 * (TILE + UNDER);
            }
            if !results {
                grid.sections.push(kit::Section {
                    top: start,
                    end: top,
                    mark,
                    name: collection.name.to_owned(),
                    id: collection.id.to_owned(),
                    folded: shut,
                });
            }
        }
        // The first is the one the foot names until another is pointed at.
        let first = grid
            .tiles
            .iter()
            .position(|tile| matches!(tile.item, Item::Sticker { .. }));
        grid.height = top;
        tab.previews = kit::Previews::default();
        tab.grid = grid;
        tab.headings = headings;
        tab.places = places;
        picker.hover = first;
    }

    /// Tells the core the pictures of the tiles in sight, and the packs'
    /// first stickers the rail shows; it lets go of the rest.
    pub(super) fn ask_stickers(&mut self, cx: &mut Cx<'_>) {
        let picker = &mut *self;
        let scroll = picker.scroll;
        let Some(tab) = &mut picker.stickers else {
            return;
        };
        let covers = kit::rail_range(tab.rail, tab.grid.sections.len());
        let Some(indices) = tab
            .previews
            .changed(&tab.grid, scroll, covers != tab.requested_covers)
        else {
            return;
        };
        tab.requested_covers = covers.clone();
        let capacity = indices.len() + covers.len();

        let mut asked = Vec::with_capacity(capacity);
        let mut add = |url: &String| {
            if !url.is_empty() && !asked.contains(url) {
                asked.push(url.clone());
            }
        };
        for &index in indices {
            match &tab.grid.tiles[index].item {
                Item::Sticker { picture, .. } => add(picture),
                Item::Add => {}
                Item::Heading(_) => {
                    if let Some(&section) = tab.headings.get(&index)
                        && let Mark::Sticker(url) = &tab.grid.sections[section].mark
                    {
                        add(url);
                    }
                }
            }
        }
        for section in &tab.grid.sections[covers] {
            if let Mark::Sticker(url) = &section.mark {
                add(url);
            }
        }
        cx.client.dispatch(Action::StickersShown(asked));
    }

    pub(super) fn stickers_search(&mut self, text: String, cx: &mut Cx<'_>) -> Task<Message> {
        cx.dispatch(Action::SearchStickers(text));
        self.scroll_grid(0.0)
    }

    fn sticker_item(&self, index: usize) -> Option<&Item> {
        Some(&self.stickers.as_ref()?.grid.tiles.get(index)?.item)
    }

    /// Whether the sticker at `index` is a favourite.
    pub(super) fn sticker_starred(&self, index: usize) -> Option<bool> {
        match self.sticker_item(index)? {
            Item::Sticker { favorite, .. } => Some(*favorite),
            Item::Heading(_) | Item::Add => None,
        }
    }

    pub(super) fn sticker_pick(&self, index: usize, cx: &mut Cx<'_>) -> Task<Message> {
        let Some(Item::Sticker {
            id, usable: true, ..
        }) = self.sticker_item(index)
        else {
            return Task::none();
        };
        let id = id.clone();
        cx.dispatch(Action::PickSticker(id));
        self.ask_close(cx)
    }

    /// Enter sends the sticker the foot names.
    pub(super) fn sticker_first(&self, cx: &mut Cx<'_>) -> Task<Message> {
        match self.hover {
            Some(index) => self.sticker_pick(index, cx),
            None => Task::none(),
        }
    }

    pub(super) fn sticker_star(&self, index: usize, cx: &mut Cx<'_>) {
        if let Some(Item::Sticker { id, .. }) = self.sticker_item(index) {
            let id = id.clone();
            cx.dispatch(Action::FavoriteSticker(id));
        }
    }
}

impl<'a> View<'a> {
    /// A collection's mark, `side` across, an icon in `ink`.
    fn sticker_mark(self, mark: &Mark, side: u32, ink: iced::Color) -> Element<'a, Message> {
        let look = self.cx.look;
        match mark {
            Mark::Star => look.glyph(Icon::StarFilled, side, ink).into(),
            Mark::Clock => look.glyph(Icon::Clock, side, ink).into(),
            Mark::Server(url) => self.place_icon(url, side),
            Mark::Letters(letters) => kit::letters(letters, side as f32, look.theme),
            Mark::Sticker(url) => self.sticker_shot(url, side as f32),
        }
    }

    /// A sticker's picture, `side` across.
    fn sticker_shot(self, url: &str, side: f32) -> Element<'a, Message> {
        let shown = match self.cx.state.stickers.pictures.get(url) {
            Some(StickerPicture::Shown(picture)) => Some(picture),
            _ => None,
        };
        self.cx.picker_shot(
            &self.s.previews,
            Shot::new(shown, Size::new(side, side))
                .animation_kind(crate::layout::AnimationKind::Sticker)
                .fit(Fit::Contain)
                .bare(),
        )
    }

    pub(super) fn stickers_view(self, picker: &'a Picker) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let Some(tab) = &picker.stickers else {
            return Space::new().into();
        };
        let state = self.cx.state;
        // The sticker pointed at gives its name for the field's words.
        let words = picker
            .hover
            .filter(|_| picker.pointed)
            .and_then(|index| match &tab.grid.tiles.get(index)?.item {
                Item::Sticker { name, .. } => Some(name.as_str()),
                Item::Heading(_) | Item::Add => None,
            })
            .unwrap_or(tr("Find the perfect sticker"));
        let header = kit::header(
            kit::search_field(&picker.field, words, look),
            40.0,
            false,
            theme,
        );
        let sections = &tab.grid.sections;
        let current = tab.grid.current(picker.scroll);
        let covers = kit::rail_range(tab.rail, sections.len());
        let icon = |mark: &Mark| matches!(mark, Mark::Star | Mark::Clock);
        let server = |mark: &Mark| matches!(mark, Mark::Server(_) | Mark::Letters(_));
        let marks = sections.iter().enumerate().map(|(index, section)| {
            let ink = kit::rail_ink(
                theme,
                current == Some(index),
                picker.rail_hover == Some(index),
            );
            let next = sections.get(index + 1);
            let small = icon(&section.mark);
            kit::Mark {
                face: if covers.contains(&index) {
                    self.sticker_mark(&section.mark, if small { 24 } else { 32 }, ink)
                } else {
                    Space::new().into()
                },
                icon: !server(&section.mark),
                gap: if small && next.is_some_and(|next| icon(&next.mark)) {
                    2.0
                } else {
                    8.0
                },
                line: server(&section.mark) && next.is_some_and(|next| !server(&next.mark)),
            }
        });
        let rail = kit::rail(
            marks,
            current,
            picker.rail_hover,
            None,
            picker.tab,
            theme,
        );
        let heading = |index: usize| {
            sections.get(index).map(|section| {
                let mark = if let Mark::Sticker(url) = &section.mark {
                    // A pack's cover is smaller beside its name.
                    self.sticker_shot(url, 12.0)
                } else {
                    self.sticker_mark(&section.mark, 16, theme.text)
                };
                kit::heading(Some(mark), &section.name, section.folded, index, look)
            })
        };
        let chosen = theme.grey(0x33, 0x3d);
        let rows = tab
            .grid
            .rows(picker.scroll, picker.built, |index, item, _| match item {
                Item::Heading(_) => tab
                    .headings
                    .get(&index)
                    .and_then(|section| heading(*section))
                    .unwrap_or_else(|| Space::new().into()),
                Item::Add => self.add_sticker(index, picker.hover == Some(index)),
                Item::Sticker {
                    picture, usable, ..
                } => {
                    let mut face = stack![
                        container(self.sticker_shot(picture, PICTURE)).center(TILE)
                    ];
                    if !usable {
                        // At 40% of its light, under a lock.
                        let veil = crate::style::faded(theme.raised, 0.6);
                        face = face.push(
                            container(look.glyph(Icon::Lock, 16, theme.text))
                                .center(TILE)
                                .style(move |_| crate::style::rounded(veil, 4)),
                        );
                    }
                    let lit = (picker.hover == Some(index)).then_some(chosen);
                    let tile = button(face)
                        .padding(0)
                        .width(TILE)
                        .height(TILE)
                        .on_press(Message::Picker(Event::Pick(index)))
                        .style(move |_, _| button::Style {
                            background: lit.map(Into::into),
                            border: crate::style::round(8),
                            ..Default::default()
                        });
                    mouse_area(tile)
                        .on_enter(Message::Picker(Event::Hover(index)))
                        .on_exit(Message::Picker(Event::Left(index)))
                        .on_right_press(Message::Picker(Event::Menu(index)))
                        .into()
                }
            });
        let grid: Element<'a, Message> = if tab.grid.tiles.is_empty() {
            let words = state.stickers.error.clone().unwrap_or_else(|| {
                if state.stickers.query.trim().is_empty() {
                    String::new()
                } else {
                    tr("No stickers match your search").into()
                }
            });
            kit::note(words, theme)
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
        let pointed = picker
            .hover
            .and_then(|index| match &tab.grid.tiles.get(index)?.item {
                Item::Sticker {
                    name,
                    picture,
                    favorite,
                    from,
                    ..
                } => Some((name, picture, *favorite, *from)),
                Item::Heading(_) | Item::Add => None,
            });
        let foot = pointed.map(|(name, picture, favorite, from)| {
            let from = from.and_then(|place| {
                let (name, mark) = tab.places.get(usize::from(place))?;
                Some((name.clone(), self.sticker_mark(mark, 32, theme.text)))
            });
            kit::foot(
                self.sticker_shot(picture, 28.0),
                name.clone(),
                favorite,
                from,
                look,
            )
        });
        column![
            header,
            row![rail, column![grid].push(foot).height(Length::Fill)].height(Length::Fill),
        ]
        .height(Length::Fill)
        .into()
    }

    /// The tile after the open server's stickers that adds one.
    fn add_sticker(self, index: usize, over: bool) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let ground = if over {
            theme.grey(0x1f, 0x33)
        } else {
            theme.sunken
        };
        let disc = iced::Background::Gradient(iced::Gradient::Linear(
            iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
                .add_stop(0.0, crate::style::hex(0x3e_70dd))
                .add_stop(1.0, crate::style::hex(0xb3_77f3)),
        ));
        let face = column![
            Space::new().height(15),
            container(look.glyph(Icon::PlusSmall, 18, iced::Color::WHITE))
                .center(36)
                .style(move |_| container::Style {
                    background: Some(disc),
                    border: crate::style::round(18),
                    ..Default::default()
                }),
            Space::new().height(15),
            text(tr("Add Sticker"))
                .size(12)
                .line_height(iced::Pixels(16.0))
                .font(crate::fonts::MEDIUM)
                .color(theme.text)
                .wrapping(text::Wrapping::None),
        ]
        .align_x(Alignment::Center)
        .width(Length::Fill);
        mouse_area(
            button(face)
                .padding(1)
                .width(TILE)
                .height(TILE)
                .on_press(Message::Picker(Event::Add(SettingsSection::Stickers)))
                .style(move |_, _| button::Style {
                    background: Some(ground.into()),
                    border: crate::style::round(8),
                    ..Default::default()
                }),
        )
        .on_enter(Message::Picker(Event::Hover(index)))
        .on_exit(Message::Picker(Event::Left(index)))
        .into()
    }
}
