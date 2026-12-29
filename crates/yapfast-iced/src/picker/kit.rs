//! What the expression picker's tabs share, all as Discord's client has it:
//! the tabs over them, the search field, the rail of sections down the left
//! that the grid jumps by, the grid itself (tiles placed at their own boxes,
//! of which only those near the viewport are built), a section's heading,
//! which folds it, a favourite's star, the foot that names what's pointed at,
//! and the masonry GIFs are placed in.

use crate::widgets::scroll_view;
use iced::{
    Alignment, Element, Length, Padding, Rectangle, Size,
    widget::{Id, button, column, container, mouse_area, row, text},
};

use super::{Event, Tab};
use crate::{
    app::Message,
    controls::{bar, lights, lit_style},
    field::{self, Draft, Field},
    fonts::{MEDIUM, REGULAR, SEMIBOLD},
    look::Look,
    pictures::Icon,
    style::{rounded, scrollbar},
    sync::MARGIN,
    theme::Theme,
    widgets::Rows,
};
use yapfast_core::i18n::tr;

/// The grid's scrollable and the search field, for the app's tasks.
pub const GRID: &str = "picker-grid";
pub const FIELD: &str = "picker-field";
/// The rail's width, its buttons', and the room under a server's.
pub const RAIL: f32 = 48.0;
const RAIL_BUTTON: f32 = 32.0;
const RAIL_GAP: f32 = 8.0;
/// A section's heading's height, and the grid's room beside its tiles, with
/// its scroll bar's.
pub const HEADING: f32 = 32.0;
pub const INSET: f32 = 8.0;
pub const GUTTER: f32 = 8.0;
/// The foot's height.
const FOOT: f32 = 48.0;

/// Include a button on either side. The top padding matches the gap.
pub fn rail_range(scroll: Scroll, count: usize) -> std::ops::Range<usize> {
    let step = RAIL_BUTTON + RAIL_GAP;
    let top = scroll
        .top
        .min((count as f32 * step - scroll.height).max(0.))
        .max(0.);
    let first = (top / step).floor() as usize;
    let last = ((top + scroll.height) / step).ceil() as usize;
    first.saturating_sub(1)..(last + 1).min(count)
}

/// How far the grid is scrolled and how tall it shows.
#[derive(Clone, Copy, Debug)]
pub struct Scroll {
    pub top: f32,
    pub height: f32,
}

impl Default for Scroll {
    fn default() -> Self {
        Self {
            top: 0.0,
            height: 300.0,
        }
    }
}

/// A tile of the grid, in its box from the grid's corner.
pub struct Tile<T> {
    pub at: Rectangle,
    pub item: T,
}

/// A section the rail jumps to: where its tiles start and end down the
/// grid, what its button shows, and its name, which the foot says while
/// the pointer is on the button.
pub struct Section<S> {
    pub top: f32,
    pub end: f32,
    pub mark: S,
    pub name: String,
    /// What it's kept folded by, and whether it is.
    pub id: String,
    pub folded: bool,
}

/// The tiles a tab laid out, its sections, and the grid's height.
pub struct Grid<T, S = ()> {
    pub tiles: Vec<Tile<T>>,
    pub sections: Vec<Section<S>>,
    pub height: f32,
    tallest: f32,
    unordered: bool,
}

impl<T, S> Default for Grid<T, S> {
    fn default() -> Self {
        Self {
            tiles: Vec::new(),
            sections: Vec::new(),
            height: 0.0,
            tallest: 0.0,
            unordered: false,
        }
    }
}

impl<T, S> Grid<T, S> {
    pub fn place(&mut self, at: Rectangle, item: T) {
        self.height = self.height.max(at.y + at.height);
        self.tallest = self.tallest.max(at.height);
        self.unordered |= self.tiles.last().is_some_and(|last| last.at.y > at.y);
        self.tiles.push(Tile { at, item });
    }

    // Masonry places tiles in top-edge order. Bottom edges can cross:
    // keep tall tiles that start above the viewport but still overlap it.
    fn between(&self, from: f32, to: f32) -> impl Iterator<Item = (usize, &Tile<T>)> {
        let tiles = &self.tiles;
        let range = if self.unordered {
            0..tiles.len()
        } else {
            tiles.partition_point(|tile| tile.at.y + self.tallest < from)
                ..tiles.partition_point(|tile| tile.at.y <= to)
        };
        tiles[range.clone()]
            .iter()
            .enumerate()
            .filter_map(move |(offset, tile)| {
                (tile.at.y + tile.at.height >= from && tile.at.y <= to)
                    .then_some((range.start + offset, tile))
            })
    }

    /// The section the grid's top is in.
    pub fn current(&self, scroll: Scroll) -> Option<usize> {
        self.sections
            .iter()
            .position(|section| scroll.top >= section.top - 1.0 && scroll.top < section.end - 1.0)
    }

    /// The tiles in sight as the grid's list, each built by `tile`; `build`
    /// tells this layout's tiles from another's, whose state they don't take.
    pub fn rows<'a>(
        &'a self,
        scroll: Scroll,
        build: u64,
        tile: impl Fn(usize, &'a T, Size) -> Element<'a, Message>,
    ) -> Rows<'a, Message> {
        let visible = self.between(scroll.top - BUFFER, scroll.top + scroll.height + BUFFER);
        self.rows_for(visible, build, tile)
    }

    pub fn rows_for<'a>(
        &'a self,
        tiles: impl Iterator<Item = (usize, &'a Tile<T>)>,
        build: u64,
        tile: impl Fn(usize, &'a T, Size) -> Element<'a, Message>,
    ) -> Rows<'a, Message> {
        let mut rows = Rows::new(self.height);
        for (index, placed) in tiles {
            let key = build.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ index as u64;
            rows.place(key, placed.at, tile(index, &placed.item, placed.at.size()));
        }
        rows
    }
}

// Half a sticker row for widget continuity. Requests reach farther ahead.
const BUFFER: f32 = 52.0;

#[derive(Default)]
pub struct Previews {
    top: f32,
    upwards: bool,
    jumping: bool,
    indices: Option<Vec<usize>>,
}

impl Previews {
    /// Keep less behind the viewport. Reuse the indices and skip rebuilding
    /// URL lists when the same tiles are still in reach.
    pub fn changed<T, S>(
        &mut self,
        grid: &Grid<T, S>,
        scroll: Scroll,
        force: bool,
    ) -> Option<&[usize]> {
        let distance = (scroll.top - self.top).abs();
        if distance > 0.0 {
            // A jump beyond the entire prefetch window cannot use that
            // extra row of pictures. Restore it as soon as motion slows.
            self.jumping = self.indices.is_some() && distance > scroll.height + MARGIN;
        }
        if scroll.top < 1.0 || distance >= 16.0 {
            self.upwards = scroll.top >= 1.0 && scroll.top < self.top;
            self.top = scroll.top;
        }
        let (before, after) = if self.jumping {
            (BUFFER, BUFFER)
        } else if self.upwards {
            (MARGIN, BUFFER)
        } else {
            (BUFFER, MARGIN)
        };
        let bottom = scroll.top + scroll.height;
        let candidates = || grid.between(scroll.top - before, bottom + after);
        let indices = || candidates().map(|(index, _)| index);
        if !force
            && self
                .indices
                .as_ref()
                .is_some_and(|old| old.iter().copied().eq(indices()))
        {
            return None;
        }
        let asked = self.indices.get_or_insert_with(Vec::new);
        asked.clear();
        asked.extend(indices());
        Some(asked)
    }
}

/// The tabs over the composer's picker: Discord's three, then one for each
/// plugin that draws a `picker.tab`, named by the plugin. `plugin` is the
/// plugin's tab chosen, when one is.
pub fn tabs<'a>(
    cx: crate::ctx::Ctx<'a>,
    chosen: Tab,
    plugin: Option<&str>,
) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let tab = |label: String, on: bool, press: Message| {
        let (rest, lit) = (theme.text, theme.strong());
        let (active, held, hover) = (
            theme.grey(0x1f, 0x33),
            theme.grey(0x33, 0x3d),
            theme.grey(0x33, 0x33),
        );
        button(
            text(label)
                .size(14.0)
                .font(SEMIBOLD)
                .height(Length::Fill)
                .align_y(Alignment::Center),
        )
        .padding([0, 12])
        .height(30)
        .on_press(press)
        .style(move |_, status| {
            let over = lights(status);
            button::Style {
                background: match (on, over) {
                    (true, true) => Some(held.into()),
                    (true, false) => Some(active.into()),
                    (false, true) => Some(hover.into()),
                    (false, false) => None,
                },
                text_color: if on || over { lit } else { rest },
                border: crate::style::round(8),
                ..Default::default()
            }
        })
    };
    let own = |label: &str, which: Tab| {
        tab(
            label.to_owned(),
            plugin.is_none() && which == chosen,
            Message::Picker(Event::Tab(which)),
        )
    };
    #[cfg_attr(
        not(feature = "plugins"),
        allow(unused_mut, reason = "only plugins add tabs")
    )]
    let mut tabs = row![
        own(tr("GIFs"), Tab::Gifs),
        own(tr("Stickers"), Tab::Stickers),
        own(tr("Emoji"), Tab::Emoji)
    ]
    .spacing(8);
    #[cfg(feature = "plugins")]
    for name in crate::plugin_slots::picker_tabs(cx) {
        // Its name is the tab's, so no plugin's tab passes for Gabbro's.
        // Long names end in an ellipsis; the whole name is on hover.
        let label: String = if name.name.chars().count() > 24 {
            let mut cut: String = name.name.chars().take(23).collect();
            cut.push('…');
            cut
        } else {
            name.name.clone()
        };
        let cut = label != name.name;
        let face = tab(
            label,
            plugin == Some(name.id.as_str()),
            Message::Picker(Event::PluginTab(name.id.clone())),
        );
        // The credit with the credits on; else the whole name, if cut.
        let tip =
            crate::plugin_slots::credit_tip(cx, name).or_else(|| cut.then(|| name.name.clone()));
        tabs = tabs.push(match tip {
            Some(tip) => iced::widget::tooltip(
                face,
                crate::controls::tip(theme, tip),
                iced::widget::tooltip::Position::Bottom,
            )
            .into(),
            None => Element::from(face),
        });
    }
    #[cfg(not(feature = "plugins"))]
    let _ = plugin;
    container(tabs)
        .padding(Padding::ZERO.top(16).left(16).bottom(12))
        .into()
}

/// The bar over the grid, `height` of `content` tall, with the line under it.
/// Without the tabs over it (`alone`) it keeps their room above.
pub fn header<'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
    alone: bool,
    theme: &Theme,
) -> Element<'a, Message> {
    column![
        container(content)
            .padding(
                Padding::ZERO
                    .left(16)
                    .right(16)
                    .bottom(12)
                    .top(if alone { 16 } else { 0 }),
            )
            .height(height + if alone { 28.0 } else { 12.0 })
            .width(Length::Fill),
        bar(theme.border_subtle(), Length::Fill, 1)
    ]
    .into()
}

/// The search field: its glass, what's typed, and while there's something
/// typed the cross that clears it.
pub fn search_field<'a>(
    draft: &'a Draft,
    placeholder: impl Into<String>,
    look: Look<'a>,
) -> Element<'a, Message> {
    let theme = look.theme;
    let (ground, line) = (theme.input(), theme.border_normal());
    let field = Field::new(
        draft,
        Id::new(FIELD),
        placeholder.into(),
        |event| Message::Picker(Event::Field(event)),
        field::Colors {
            ground: iced::Color::TRANSPARENT,
            text: theme.text,
            placeholder: theme.ink(0x8f_9097, 0x7d_7e87),
            selection: theme.token_colour("selection", theme.selection),
        },
    )
    // The field's ring while it has the keys.
    .ring(theme.accent)
    .ring_width(2.0)
    .single()
    .size(16.0)
    .radius(8.0)
    .padding(Padding {
        top: 9.0,
        right: if draft.is_empty() { 12.0 } else { 38.0 },
        bottom: 7.0,
        left: 39.0,
    });
    let mut layers = iced::widget::stack![
        container(iced::widget::Space::new())
            .width(Length::Fill)
            .height(40)
            .style(move |_| container::Style {
                background: Some(ground.into()),
                border: crate::style::edge(line, 8),
                ..Default::default()
            }),
        field,
        container(look.glyph(Icon::Search, 16, theme.secondary))
            .padding(Padding::ZERO.left(12).top(12)),
    ];
    if !draft.is_empty() {
        layers = layers.push(
            container(
                look.icon_button(Icon::X, tr("Clear"), Message::Picker(Event::Clear))
                    .size(30.0, 16),
            )
            .width(Length::Fill)
            .align_x(Alignment::End)
            .padding(Padding::from([5, 5])),
        );
    }
    container(layers).height(40).width(Length::Fill).into()
}

/// A section's button on the rail.
pub struct Mark<'a> {
    pub face: Element<'a, Message>,
    /// An icon, which has a ground of its own under the pointer, not a
    /// server's or a pack's picture.
    pub icon: bool,
    /// The room under it, and whether a line parts it from the next.
    pub gap: f32,
    pub line: bool,
}

/// The ink of an icon on the rail.
pub fn rail_ink(theme: &Theme, chosen: bool, over: bool) -> iced::Color {
    if chosen {
        theme.strong()
    } else if over {
        theme.text
    } else {
        theme.secondary
    }
}

/// The rail: a button per section, its mark in it, the one the grid's top
/// is in marked at the rail's edge; a press jumps there. `foot` stands over
/// its end.
pub fn rail<'a>(
    marks: impl IntoIterator<Item = Mark<'a>>,
    current: Option<usize>,
    over: Option<usize>,
    foot: Option<Element<'a, Message>>,
    tab: Tab,
    theme: &'a Theme,
) -> Element<'a, Message> {
    let (wash, base, ink) = (theme.hover, theme.sunken, theme.strong());
    let mut rail = column![].padding(Padding::ZERO.top(8).bottom(8)).width(RAIL);
    for (index, mark) in marks.into_iter().enumerate() {
        let (chosen, pointed) = (current == Some(index), over == Some(index));
        let icon = mark.icon;
        let section = button(container(mark.face).center(RAIL_BUTTON))
            .padding(0)
            .width(RAIL_BUTTON)
            .height(RAIL_BUTTON)
            .on_press(Message::Picker(Event::Jump(index)))
            .style(move |_, status| button::Style {
                background: (icon && lights(status) && !chosen).then(|| wash.into()),
                border: crate::style::round(4),
                ..Default::default()
            });
        let pill = if chosen {
            Some(24.0)
        } else if pointed {
            Some(16.0)
        } else {
            None
        };
        let pill: Element<'a, Message> = match pill {
            // The outer 4 px of a pill whose corners are 8 round, the rest of
            // it past the rail's edge.
            Some(height) => container(crate::widgets::Above::new(
                container(crate::widgets::Overhang::new(
                    container(iced::widget::Space::new())
                        .width(16)
                        .height(height)
                        .style(move |_| rounded(ink, 8)),
                    -12.0,
                    0.0,
                ))
                .width(4)
                .height(height),
                0.0,
            ))
                .width(8)
                .height(RAIL_BUTTON)
                .align_y(Alignment::Center)
                .into(),
            None => iced::widget::Space::new().width(8).height(RAIL_BUTTON).into(),
        };
        rail = rail.push(
            mouse_area(row![pill, section])
                .on_enter(Message::Picker(Event::RailHover(index)))
                .on_exit(Message::Picker(Event::RailLeft(index))),
        );
        if mark.line {
            rail = rail.push(
                container(bar(theme.border_subtle(), RAIL_BUTTON, 1)).padding(Padding {
                    top: 12.0,
                    right: 8.0,
                    bottom: 12.0,
                    left: 8.0,
                }),
            );
        } else {
            rail = rail.push(iced::widget::Space::new().height(mark.gap));
        }
    }
    // It scrolls when its sections outgrow it, with no bar.
    let mut rail = scroll_view(rail).barless();
    if tab == Tab::Stickers {
        rail = rail.on_scroll(|viewport| {
            Message::Picker(Event::StickerRail(Scroll {
                top: viewport.absolute_offset().y,
                height: viewport.bounds().height,
            }))
        });
    }
    let mut layers = iced::widget::stack![container(rail).width(RAIL).height(Length::Fill)];
    if let Some(foot) = foot {
        layers = layers.push(
            container(foot)
                .width(RAIL)
                .height(Length::Fill)
                .align_y(Alignment::End),
        );
    }
    container(layers)
        .width(RAIL)
        .height(Length::Fill)
        .style(move |_| rounded(base, crate::style::corners([0.0, 0.0, 0.0, 7.0])))
        .into()
}

/// The rail's shortcut to Unicode's own emoji, over its end while many
/// servers' come before them.
pub fn rail_shortcut<'a>(index: usize, look: Look<'a>) -> Element<'a, Message> {
    let theme = look.theme;
    let base = theme.sunken;
    column![
        bar(theme.border_normal(), RAIL, 1),
        button(container(look.glyph(Icon::Smile, 24, theme.secondary)).center(Length::Fill))
            .padding(0)
            .width(RAIL)
            .height(47)
            .on_press(Message::Picker(Event::Jump(index)))
            .style(move |_, _| button::Style {
                background: Some(base.into()),
                border: iced::Border {
                    radius: crate::style::corners([0.0, 0.0, 0.0, 7.0]),
                    ..Default::default()
                },
                ..Default::default()
            }),
    ]
    .into()
}

/// A section's heading over its tiles: its mark, its name, and the chevron
/// that says whether it's folded, which a press on it changes.
pub fn heading<'a>(
    mark: Option<Element<'a, Message>>,
    name: &str,
    folded: bool,
    index: usize,
    look: Look<'a>,
) -> Element<'a, Message> {
    let theme = look.theme;
    let (ground, rest, lit) = (theme.raised, theme.text, theme.strong());
    let mut line = row![].spacing(4).align_y(Alignment::Center);
    if let Some(mark) = mark {
        line = line.push(mark);
    }
    line = line
        .push(
            text(name.to_owned())
                .size(14)
                .line_height(iced::Pixels(18.0))
                .font(SEMIBOLD)
                .wrapping(text::Wrapping::None),
        )
        .push(look.glyph(
            if folded {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            },
            16,
            rest,
        ));
    container(
        button(line)
            .padding(0)
            .on_press(Message::Picker(Event::Fold(index)))
            .style(move |_, status| button::Style {
                text_color: if lights(status) { lit } else { rest },
                ..Default::default()
            }),
    )
    .padding(Padding::ZERO.left(8).right(4))
    .height(HEADING)
    .width(Length::Fill)
    .clip(true)
    .align_y(Alignment::Center)
    .style(move |_| crate::style::fill(ground))
    .into()
}

/// The heading of the section the grid's top is in, over the grid's top,
/// `width` wide: the next one pushes it up as it comes.
pub fn stuck<'a, S>(
    grid: Element<'a, Message>,
    section: &Section<S>,
    scroll: Scroll,
    width: f32,
    heading: Element<'a, Message>,
) -> Element<'a, Message> {
    let up = (section.end - scroll.top - HEADING).min(0.0).round();
    iced::widget::stack![
        grid,
        container(crate::widgets::Overhang::new(
            container(heading).width(width).height(HEADING),
            0.0,
            up,
        ))
        .width(width)
        .height(HEADING)
        .clip(true)
    ]
    .into()
}

/// A small thing at a corner of the tile it's stacked over, `inset` in.
pub fn pinned<'a>(
    child: impl Into<Element<'a, Message>>,
    x: Alignment,
    y: Alignment,
    inset: f32,
) -> Element<'a, Message> {
    container(child)
        .padding(inset)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(x)
        .align_y(y)
        .into()
}

/// The grid's scrollable, reporting where it's scrolled to. Its bar shows
/// `always`, or while the pointer is over it.
pub fn grid<'a>(rows: Rows<'a, Message>, always: bool, theme: &Theme) -> Element<'a, Message> {
    let bar = scrollbar(theme);
    scroll_view(rows)
        .id(Id::new(GRID))
        .on_scroll(|viewport| Message::Picker(Event::Scrolled(viewport)))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(if always { bar.always() } else { bar })
        .into()
}

/// What the grid says in place of tiles.
pub fn note<'a>(words: String, theme: &Theme) -> Element<'a, Message> {
    container(
        text(words)
            .size(16)
            .color(theme.muted)
            .align_x(Alignment::Center),
    )
    .padding(Padding::from([40, 24]))
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .into()
}

/// The foot: what's pointed at at 28 px, its name, where it's from, and that
/// place's picture.
pub fn foot<'a>(
    picture: Element<'a, Message>,
    name: String,
    favorite: bool,
    from: Option<(String, Element<'a, Message>)>,
    look: Look<'a>,
) -> Element<'a, Message> {
    let theme = look.theme;
    let ground = theme.sunken;
    let mut title = row![].spacing(3).height(20).align_y(Alignment::Center);
    if favorite {
        title = title.push(look.glyph(Icon::StarFilled, 15, theme.text));
    }
    title = title.push(
        text(name)
            .size(16)
            .line_height(iced::Pixels(20.0))
            .font(SEMIBOLD)
            .color(theme.text)
            .wrapping(text::Wrapping::None),
    );
    let mut words = column![title];
    let mut place = None;
    if let Some((from, face)) = from {
        let small = |words: String, font| {
            text(words)
                .size(12)
                .line_height(iced::Pixels(16.0))
                .font(font)
                .color(theme.secondary)
                .wrapping(text::Wrapping::None)
        };
        let whole = yapfast_core::i18n::fill(tr("from {}"), &[&"\u{1}"]);
        let (before, after) = whole.split_once('\u{1}').unwrap_or((&whole, ""));
        words = words.push(row![
            small(before.to_owned(), REGULAR),
            small(from, SEMIBOLD),
            small(after.to_owned(), REGULAR)
        ]);
        place = Some(face);
    }
    let line = row![
        container(picture).center(28),
        container(words).width(Length::Fill).clip(true)
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .push(place);
    column![
        bar(theme.border_normal(), Length::Fill, 1),
        container(line)
            .padding([0, 16])
            .height(FOOT - 1.0)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .style(move |_| rounded(ground, crate::style::corners([0.0, 0.0, 7.0, 0.0])))
    ]
    .into()
}

/// A place without a picture of its own, by its letters, `side` across.
pub fn letters<'a>(words: &str, side: f32, theme: &Theme) -> Element<'a, Message> {
    let ground = theme.grey(0x1f, 0x1f);
    container(
        text(words.to_owned())
            .size(crate::rail::acronym_size(words, side))
            .font(MEDIUM)
            .color(theme.channel_white)
            .wrapping(text::Wrapping::None),
    )
    .center(side)
    .clip(true)
    .style(move |_| rounded(ground, side * 0.3))
    .into()
}

/// The panel the picker is drawn on: raised, edged and shadowed.
/// The picker frame with a clear ground when theme art or glass is drawn
/// beneath it by the shared surface renderer.
pub fn frame<'a>(
    content: impl Into<Element<'a, Message>>,
    size: Size,
    theme: &'a Theme,
    transparent: bool,
) -> Element<'a, Message> {
    let raised = if transparent {
        iced::Color::TRANSPARENT
    } else {
        theme.raised
    };
    let edge = theme.border_subtle();
    container(container(content).clip(true))
        .padding(1)
        .width(size.width)
        .height(size.height)
        .style(move |_| {
            crate::style::surface_panel(theme, "picker", raised, edge, 8.0)
                .shadow(theme.surface_shadow("picker", crate::style::high_shadow()))
        })
        .into()
}

/// A favourite's star, `side` across with its `glyph` in it, on the
/// panel's ground: gold while it's a favourite.
pub fn star<'a>(
    look: crate::look::Look<'_>,
    on: bool,
    side: f32,
    glyph: u32,
    message: Message,
) -> Element<'a, Message> {
    let theme = look.theme;
    let (icon, tint) = if on {
        (Icon::StarFilled, crate::style::hex(crate::style::CROWN))
    } else {
        (Icon::Star, theme.text)
    };
    let panel = theme.panel;
    button(container(look.glyph(icon, glyph, tint)).center(side))
        .padding(0)
        .width(side)
        .height(side)
        .on_press(message)
        .style(move |_, _| button::Style {
            background: Some(panel.into()),
            border: crate::style::round(side / 6.0),
            ..Default::default()
        })
        .into()
}

/// Places tiles in the shortest of its columns, leftmost on ties, as
/// Discord's GIF picker does: columns about 200 px wide, 12 px apart and
/// from the edges, at most eight.
pub struct Masonry {
    columns: Vec<f32>,
    pub width: f32,
}

impl Masonry {
    pub const GUTTER: f32 = 12.0;
    const DESIRED: f32 = 200.0;
    const MOST: f32 = 8.0;

    /// The columns of a grid `width` wide, less its gutters at the sides.
    pub fn new(width: f32) -> Self {
        let count = (width / Self::DESIRED).floor().clamp(1.0, Self::MOST);
        Self {
            columns: vec![Self::GUTTER; count as usize],
            width: (width - Self::GUTTER * (count - 1.0)) / count,
        }
    }

    /// Where a tile `height` tall goes: its left and top.
    pub fn place(&mut self, height: f32) -> (f32, f32) {
        let (column, top) = self
            .columns
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(column, top)| (column, *top))
            .unwrap_or((0, Self::GUTTER));
        self.columns[column] = top + height + Self::GUTTER;
        (
            Self::GUTTER + column as f32 * (self.width + Self::GUTTER),
            top,
        )
    }

    pub fn bottom(&self) -> f32 {
        self.columns.iter().copied().fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_masonry_keeps_tall_and_out_of_order_tiles() {
        let mut grid = Grid::<()>::default();
        for (y, height) in [
            (0., 500.),
            (0., 80.),
            (90., 80.),
            (180., 80.),
            (270., 80.),
            (520., 100.),
            (10., 220.),
        ] {
            grid.place(
                Rectangle::new(iced::Point::new(0., y), Size::new(90., height)),
                (),
            );
            for top in [0., 80., 133.5, 230., 500., 720.] {
                let expected = grid
                    .tiles
                    .iter()
                    .enumerate()
                    .filter(|(_, tile)| {
                        tile.at.y <= top + 100. && tile.at.y + tile.at.height >= top
                    })
                    .map(|(index, _)| index);
                assert!(
                    grid.between(top, top + 100.)
                        .map(|(index, _)| index)
                        .eq(expected)
                );
            }
        }
    }

    #[test]
    fn picker_preview_requests_follow_reversals_and_skip_unchanged_rows() {
        let mut grid = Grid::<()>::default();
        for i in 0..20 {
            grid.place(
                Rectangle::new(iced::Point::new(0., i as f32 * 100.), Size::new(90., 90.)),
                (),
            );
        }
        let mut previews = Previews::default();
        let scroll = |top| Scroll { top, height: 200. };
        let down = previews.changed(&grid, scroll(600.), false).unwrap();
        assert!(down.contains(&10) && !down.contains(&3));
        assert!(previews.changed(&grid, scroll(601.), false).is_none());
        assert!(previews.changed(&grid, scroll(601.), true).is_some());
        let up = previews.changed(&grid, scroll(550.), false).unwrap();
        assert!(up.contains(&3) && !up.contains(&10));
        let jump = previews.changed(&grid, scroll(1200.), false).unwrap();
        assert!(jump.contains(&12) && jump.contains(&14) && !jump.contains(&16));
        let slow = previews.changed(&grid, scroll(1210.), false).unwrap();
        assert!(slow.contains(&16));
    }

    #[test]
    fn masonry_fills_the_shortest_column_first() {
        let mut masonry = Masonry::new(474.0);
        assert_eq!(masonry.columns.len(), 2);
        assert_eq!(masonry.width, 231.0);
        assert_eq!(masonry.place(100.0), (12.0, 12.0));
        assert_eq!(masonry.place(300.0), (255.0, 12.0));
        // The left column is shorter, so it takes the next two.
        assert_eq!(masonry.place(50.0), (12.0, 124.0));
        assert_eq!(masonry.place(50.0), (12.0, 186.0));
        assert_eq!(masonry.bottom(), 324.0);
        assert_eq!(Masonry::new(2400.0).columns.len(), 8);
    }
}
