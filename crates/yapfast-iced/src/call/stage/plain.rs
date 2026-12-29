//! A call as Discord's client shows it, on its own themes: the tiles as
//! large as the room takes them on black, each person's in their avatar's
//! colour and a stream in a tile of its own; the channel's name over them,
//! the call's controls under them and who each tile shows, all only while
//! the pointer moves there.

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Point, Radians, Rectangle, Size, Vector,
    gradient::Linear,
    widget::{Space, button, column, container, mouse_area, pin, row, stack, text},
};
use yapfast_core::{
    i18n::tr,
    voice::{self, Participant, SharePhase},
};

use super::{
    Focus, OWN_SCREEN, Slot, call_stage, call_style, camera_shown, frame, full_shown,
    own_screen_note, paused_share_preview, popped, speaking, stage_in, stream_frame, stream_key,
    stream_viewers, watch_status, zoom_controls,
};
use crate::{
    app::{App, Message},
    call::{Event, Popup},
    controls,
    fonts::{MEDIUM, REGULAR},
    pictures::{Face, Icon},
    style::{fill, rounded},
    tile::NOTE,
    widgets::{Above, Pic, RightPress, glide},
};

/// Between tiles.
const GAP: f32 = 8.0;
/// What the grid leaves over it for the name, and under it for the controls.
const OVER: f32 = 64.0;
const UNDER: f32 = 64.0;
/// A tile's shape and corners.
const ASPECT: f32 = 16.0 / 9.0;
const RADIUS: f32 = 8.0;
/// The most tiles that shrink to fit; more scroll.
const MOST: usize = 25;
/// The strip under a large tile: its height, its tiles' widest and
/// narrowest, how many it holds, what the large tile leaves for it over and
/// under itself, and how short a call shows none.
const STRIP: f32 = 112.0;
const STRIP_WIDEST: f32 = 195.0;
const STRIP_LEAST: f32 = 124.0;
const STRIP_MOST: usize = 12;
const STRIP_ROOM: f32 = 140.0;
const STRIP_NEEDS: f32 = 384.0;
/// How far the large tile stands above the middle to make room for it.
const STRIP_LIFT: f32 = 60.0;
/// Tiles this narrow say less, or nothing.
const COMPACT: f32 = 220.0;
const NO_BUTTONS: f32 = 160.0;
const BARE: f32 = 124.0;
/// A face on a tile.
const FACE: f32 = 80.0;
/// The ring round whoever talks.
const RING: f32 = 2.0;
/// The bar over the tiles, and the shade behind it and the controls.
const HEADER: f32 = 49.0;
const SHADE: f32 = 160.0;
/// How far the controls stand from the edges, and move as they come.
const EDGE: f32 = 16.0;
const AWAY: f32 = 8.0;
/// A call this narrow drops its invite button, and then its second tray.
const NO_INVITE: f32 = 650.0;
const MINIMAL: f32 = 550.0;
/// A voice channel's chat beside its call: how wide, and what parts them.
pub(crate) const CHAT: f32 = 480.0;
pub(crate) const BETWEEN: f32 = 8.0;
/// How long the pointer rests before what lies over the tiles goes.
const REST: std::time::Duration = std::time::Duration::from_secs(2);

/// `--control-overlay-secondary-background-default` and `-hover`.
const OVERLAY: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.56,
};
const OVERLAY_LIT: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.64,
};
/// `--primary-700`, behind a stream, and `--status-speaking`.
const STREAM_GROUND: Color = Color::from_rgb8(0x1e, 0x1f, 0x22);
const SPEAKING: Color = Color::from_rgb8(0x24, 0xa6, 0x59);

// ---------------------------------------------------------------------------
// Where the tiles go

fn columns(tile: f32, room: f32) -> usize {
    (((room - tile) / (GAP + tile)).floor() + 1.0).max(1.0) as usize
}

/// The widest whole tile `count` of which fit `room`, found as Discord's
/// client finds it: by halving from a twenty-fifth of the room up.
fn tile_width(count: usize, room: Size) -> f32 {
    let fits = |width: f32| {
        let height = width / ASPECT;
        let rows = (room.height - height) / (GAP + height);
        let columns = columns(width, room.width) as f32;
        if count > MOST {
            columns * (rows.ceil() + 1.0) > MOST as f32
        } else {
            columns * (rows.floor() + 1.0) >= count as f32
        }
    };
    let mut from = (room.width / 25.0).floor();
    let mut left = room.width - from;
    while left > 0.0 {
        let half = (left / 2.0).floor();
        let at = from + half;
        if fits(at) {
            from = at + 1.0;
            left -= half + 1.0;
        } else {
            left = half;
        }
    }
    (from - 1.0).max(1.0)
}

/// On whole pixels, as each tile's frames are made.
fn whole(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    let (left, top) = (x.round(), y.round());
    Rectangle::new(
        Point::new(left, top),
        Size::new((x + width).round() - left, (y + height).round() - top),
    )
}

/// Each tile's place in a grid on a stage of `size`, and how tall they are
/// together with the room over and under them.
pub(super) fn grid(count: usize, size: Size) -> (Vec<Rectangle>, f32) {
    if count == 0 {
        return (Vec::new(), size.height);
    }
    let room = Size::new(
        (size.width - 2.0 * GAP).max(1.0),
        (size.height - OVER - UNDER).max(1.0),
    );
    let width = tile_width(count, room);
    let columns = columns(width, room.width);
    let rows = count.div_ceil(columns);
    let row = (width / ASPECT).floor() + GAP;
    let top = OVER + ((room.height - row * rows as f32).max(0.0) / 2.0);
    let tiles = (0..count)
        .map(|place| {
            let line = place / columns;
            let here = (count - line * columns).min(columns) as f32;
            let left = (size.width - here * width - (here - 1.0) * GAP) / 2.0;
            whole(
                left + (place % columns) as f32 * (width + GAP),
                top + line as f32 * row,
                width,
                width / ASPECT,
            )
        })
        .collect();
    let content = (OVER + row * rows as f32 - GAP + UNDER).max(size.height);
    (tiles, content)
}

/// The strip's tiles under a large one whose foot is at `foot`, in `order`
/// (places on the stage): those it has room for, each with its place.
fn strip(order: &[usize], width: f32, foot: f32) -> Vec<(usize, Rectangle)> {
    let room = width - GAP;
    let most = ((room / (STRIP_LEAST + GAP)).floor().max(0.0) as usize)
        .min(STRIP_MOST)
        .min(order.len());
    if most == 0 {
        return Vec::new();
    }
    let count = most as f32;
    let each = (room / count - GAP).min(STRIP_WIDEST);
    let left = (width - count * each - (count - 1.0) * GAP) / 2.0;
    order
        .iter()
        .take(most)
        .enumerate()
        .map(|(at, &place)| {
            let x = left + at as f32 * (each + GAP);
            (place, whole(x, foot + GAP, each, STRIP))
        })
        .collect()
}

/// Whether a stage of `size` has room for the strip under a large tile.
pub(super) fn strip_fits(size: Size) -> bool {
    size.height > STRIP_NEEDS
}

/// The large tile's place, with the strip under it or without.
fn large(size: Size, with_strip: bool) -> Rectangle {
    let kept = if with_strip { STRIP_ROOM } else { 0.0 };
    let tall = (size.height - 2.0 * kept).max(1.0);
    let width = size.width.min(tall * ASPECT);
    let height = width / ASPECT;
    let lift = if with_strip { STRIP_LIFT } else { 0.0 };
    whole(
        (size.width - width) / 2.0,
        (size.height - height) / 2.0 - lift,
        width,
        height,
    )
}

/// The order of the strip: the streams first, then everyone by name.
fn strip_order(slots: &[Slot], people: &[Participant]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..slots.len()).collect();
    order.sort_by_cached_key(|&place| match slots[place] {
        Slot::OwnScreen => (0, String::new()),
        Slot::Stream(index) => (1, people[index].user.to_lowercase()),
        Slot::Person(index) => (2, people[index].user.to_lowercase()),
    });
    order
}

/// Where a call's tiles go, with `focused` large: each slot's place (none
/// for one with no room in the strip), how tall they are together, and the
/// strip.
pub(super) fn places(
    slots: &[Slot],
    people: &[Participant],
    focused: Option<usize>,
    size: Size,
    hide_members: bool,
) -> (Vec<Rectangle>, f32, Vec<(usize, Rectangle)>) {
    let Some(focused) = focused.filter(|&place| place < slots.len()) else {
        let (tiles, content) = grid(slots.len(), size);
        return (tiles, content, Vec::new());
    };
    let shown = strip_fits(size) && !hide_members;
    let big = large(size, shown);
    let strip = if shown {
        strip(
            &strip_order(slots, people),
            size.width,
            big.y + big.height,
        )
    } else {
        Vec::new()
    };
    let mut tiles = vec![Rectangle::new(Point::new(0.0, size.height), Size::ZERO); slots.len()];
    for &(place, at) in &strip {
        tiles[place] = at;
    }
    tiles[focused] = big;
    (tiles, size.height, strip)
}

// ---------------------------------------------------------------------------
// The view

/// A tile's part on the stage.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Grid,
    /// The large one, square where it reaches the stage's edges.
    Large {
        square: bool,
    },
    /// In the strip; `chosen` is the one shown large.
    Strip {
        chosen: bool,
    },
}

/// The call this account is in, over the whole of its room: its tiles, and
/// what lies over them while the pointer moves.
pub(crate) fn view(app: &App) -> Element<'_, Message> {
    let body: Element<'_, Message> = if full_shown(app) {
        at(app, app.window)
    } else {
        iced::widget::responsive(move |size| {
            app.call.stage_seen.set(Some(size));
            at(app, size)
        })
        .into()
    };
    crate::widgets::rests(
        body,
        !app.call.resting,
        app.call.popup.is_some(),
        REST,
        |awake| Message::Call(Event::Awake(awake)),
    )
}

/// Whether what lies over the tiles shows.
fn awake(app: &App) -> bool {
    !app.call.resting || app.call.popup.is_some()
}

fn at(app: &App, size: Size) -> Element<'_, Message> {
    let (slots, focused, tiles, content) = stage_in(app, size);
    let people = &app.client.state().voice.participants;
    let hidden = crate::call::members_hidden(app);
    let strip = match focused {
        Some(_) => places(&slots, people, focused, size, hidden).2,
        None => Vec::new(),
    };
    let awake = awake(app);
    let beside = if focused.is_some() {
        Message::Call(Event::Focus(None))
    } else {
        Message::Nothing
    };
    let mut layers =
        stack![mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(beside)];
    if slots.is_empty() && !app.call.popouts.is_empty() && !call_stage(app).slots().is_empty() {
        layers = layers.push(
            container(
                text(tr("All Participants Are Popped Out"))
                    .size(20)
                    .color(app.theme.strong()),
            )
            .center(Length::Fill),
        );
    }
    // Tiles glide to their new places as someone comes, goes or shares.
    let keys: Vec<u64> = slots
        .iter()
        .map(|slot| super::slot_key(app, *slot))
        .collect();
    glide::keep_places(&keys);
    let arrangement = glide::key((&keys, focused, full_shown(app)));
    for (place, (slot, bounds)) in slots.iter().zip(&tiles).enumerate() {
        if bounds.width <= 0.0 {
            continue;
        }
        let part = match focused {
            None => Part::Grid,
            Some(large) if large == place => Part::Large {
                square: bounds.width >= size.width - 0.5 || bounds.height >= size.height - 0.5,
            },
            Some(_) => Part::Strip { chosen: false },
        };
        let face = tile(app, place, *slot, bounds.size(), part, awake);
        let face = glide::glide(face, keys[place], arrangement);
        layers = layers.push(pin(face).x(bounds.x).y(bounds.y));
    }
    // The one shown large keeps its place in the strip, darkened.
    if let Some(large) = focused
        && let Some((_, bounds)) = strip.iter().find(|(place, _)| *place == large)
    {
        let face = tile(
            app,
            large,
            slots[large],
            bounds.size(),
            Part::Strip { chosen: true },
            awake,
        );
        layers = layers.push(pin(face).x(bounds.x).y(bounds.y));
    }
    let grid = layers.width(size.width).height(content);
    let tiles: Element<'_, Message> = if content <= size.height + 0.5 {
        grid.into()
    } else {
        crate::widgets::scroll_view(grid)
            .width(size.width)
            .height(size.height)
            .on_scroll(|viewport| Message::Call(Event::Scrolled(viewport.absolute_offset().y)))
            .into()
    };
    let mut over = column![
        container(glide::fading(
            header(app),
            awake,
            Vector::new(0.0, -AWAY)
        ))
        .height(HEADER),
        Space::new().height(Length::Fill),
    ]
    .width(size.width)
    .height(size.height);
    over = over.push(glide::fading(
        container(foot(app, size.width, focused.is_some()))
            .padding(Padding {
                top: 0.0,
                bottom: EDGE,
                left: EDGE,
                right: EDGE,
            })
            .width(Length::Fill),
        awake,
        Vector::new(0.0, AWAY),
    ));
    let mut whole = stack![
        container(tiles)
            .width(size.width)
            .height(size.height)
            .style(|_| fill(Color::BLACK)),
        Above::new(
            glide::fading(shades(size), awake, Vector::ZERO),
            0.0
        ),
    ];
    // The strip's own button, over the shades with the rest.
    if let Some(place) = focused
        && slots.len() > 1
        && strip_fits(size)
    {
        let foot = tiles_foot(&slots, people, place, size, hidden);
        let y = if hidden {
            foot - 40.0 - (72.0 - (size.height - large(size, false).height) / 2.0).max(0.0)
        } else {
            foot + 16.0
        };
        let toggle = pin(super::members_toggle(app))
            .x(((size.width - super::MEMBERS_WIDTH) / 2.0).round())
            .y(y.round());
        whole = whole.push(Above::new(
            glide::fading(toggle, awake, Vector::ZERO),
            0.0,
        ));
    }
    whole
        .push(Above::new(over, 0.0))
        .width(size.width)
        .height(size.height)
        .into()
}

/// Where the large tile ends.
fn tiles_foot(
    slots: &[Slot],
    people: &[Participant],
    focused: usize,
    size: Size,
    hidden: bool,
) -> f32 {
    let (tiles, _, _) = places(slots, people, Some(focused), size, hidden);
    tiles[focused].y + tiles[focused].height
}

/// The black running in from the call's top and its foot, behind its name
/// and its controls.
fn shades<'a>(size: Size) -> Element<'a, Message> {
    let run = |turn: f32| {
        let mut linear = Linear::new(Radians(turn));
        for (at, alpha) in [
            (0.0, 1.0),
            (0.19, 0.738),
            (0.34, 0.541),
            (0.47, 0.382),
            (0.65, 0.194),
            (0.802, 0.075),
            (0.91, 0.021),
            (1.0, 0.0),
        ] {
            linear = linear.add_stop(at, Color { a: alpha, ..Color::BLACK });
        }
        container(Space::new())
            .width(Length::Fill)
            .height(SHADE.min(size.height / 2.0))
            .style(move |_| container::Style {
                background: Some(iced::Background::Gradient(linear.into())),
                ..Default::default()
            })
    };
    column![
        run(std::f32::consts::PI),
        Space::new().height(Length::Fill),
        run(0.0),
    ]
    .width(size.width)
    .height(size.height)
    .into()
}

/// The channel's name over the tiles, and the way to its chat; a DM's own
/// header over its call.
fn header(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let header = &app.header;
    if header.direct {
        return crate::header::view(app.ctx());
    }
    let mut line = row![
        container(app.look().glyph(Icon::Volume, 20, theme.channel_read))
            .padding(Padding::ZERO.right(1))
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let name = text(header.name.as_str())
        .size(16)
        .line_height(iced::Pixels(20.0))
        .font(theme.header_font(MEDIUM))
        .color(theme.channel_white)
        .wrapping(text::Wrapping::None);
    line = line.push(container(name).width(Length::Fill).clip(true));
    if header.voice_chat.is_some() && !chat_beside(app) {
        line = line.push(bare_button(
            app,
            Icon::ChatBubble,
            tr("Show Chat"),
            true,
            Message::Side(crate::sidebar::Event::VoiceChat(true)),
        ));
    }
    container(line)
        .padding(Padding::ZERO.left(15).right(EDGE))
        .width(Length::Fill)
        .height(HEADER)
        .align_y(Alignment::Center)
        .into()
}

/// The voice channel's chat stands beside its call.
pub(crate) fn chat_beside(app: &App) -> bool {
    app.theme.bonfire && super::voice_selected(app) && app.client.state().voice_chat
}

/// The glow behind a call not joined, from its middle: Discord's own, at
/// rest.
fn glow() -> Option<iced::advanced::image::Handle> {
    static PICTURE: std::sync::OnceLock<Option<iced::advanced::image::Handle>> =
        std::sync::OnceLock::new();
    PICTURE
        .get_or_init(|| {
            let whole = image::load_from_memory_with_format(
                include_bytes!("../../../../../assets/images/voice-glow.png"),
                image::ImageFormat::Png,
            )
            .ok()?
            .into_rgba8();
            let (width, height) = whole.dimensions();
            let mut pixels = whole.into_raw();
            crate::canvas::to_native(&mut pixels);
            Some(iced::advanced::image::Handle::from_rgba(
                width, height, pixels,
            ))
        })
        .clone()
}

/// A voice channel this account isn't in: who is there, what it's called,
/// and Join Voice, on Discord's glow.
pub(super) fn join(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let state = app.client.state();
    let id = state.selected.clone().unwrap_or_default();
    let people: &[yapfast_core::chat::VoicePerson] =
        state.selected_room().map_or(&[], |room| &room.people);
    let columns = if people.len() == 4 { 2 } else { 3 };
    let tiles = people[..people.len().min(5)].chunks(columns).map(|line| {
        let tiles = line.iter().map(|person| {
            let name = app.layout.display_name(state, &person.id, &person.name);
            let face = Face::new(person.avatar.as_deref(), name, 40.0)
                .decoration(state.cosmetics.decoration(person.decoration.as_deref()), false);
            let ground = person
                .avatar
                .as_deref()
                .and_then(|url| ctx.avatar_colour(url))
                .map_or(theme.surface_higher(), crate::style::hex);
            container(ctx.face(face))
                .center_x(160)
                .center_y(90)
                .style(move |_| rounded(ground, RADIUS))
                .into()
        });
        row(tiles).spacing(GAP).into()
    });
    let locked = state.selected_room().is_some_and(|room| room.locked);
    let can_join = !locked && state.can_join_voice(&id);
    let private = ctx.privacy.covers(crate::privacy::Detail::DisplayNames);
    let name = |person: &yapfast_core::chat::VoicePerson| {
        app.layout
            .display_name(state, &person.id, &person.name)
            .to_owned()
    };
    use yapfast_core::i18n::fill as said;
    let who = match people {
        [] => tr("No one is currently in voice").to_owned(),
        _ if private => said(tr("{} are currently in voice"), &[&people.len()]),
        [one] => said(tr("{} is currently in voice"), &[&name(one)]),
        [one, two] => said(tr("{0} and {1} are currently in voice"), &[&name(one), &name(two)]),
        [one, two, _] => said(
            tr("{0}, {1}, and {2} other are currently in voice"),
            &[&name(one), &name(two), &1],
        ),
        [one, two, rest @ ..] => said(
            tr("{0}, {1}, and {2} others are currently in voice"),
            &[&name(one), &name(two), &rest.len()],
        ),
    };
    let (rest, lit, held) = (
        Color::WHITE,
        crate::style::hex(0xe0_e0e3),
        crate::style::hex(0xc2_c2c7),
    );
    let edge = theme.border_subtle();
    let fade = if can_join { 1.0 } else { 0.5 };
    let button = button(
        container(
            text(if can_join { tr("Join Voice") } else { tr("Channel Locked") })
                .size(16)
                .line_height(iced::Pixels(20.0))
                .font(MEDIUM)
                .color(Color::BLACK.scale_alpha(fade)),
        )
        .center_y(Length::Fill),
    )
    .padding([0, 16])
    .height(40)
    .on_press_maybe(can_join.then(|| Message::Call(Event::Join(id))))
    .style(move |_, status| button::Style {
        background: Some(
            match status {
                button::Status::Hovered => lit,
                button::Status::Pressed => held,
                _ => rest,
            }
            .scale_alpha(fade)
            .into(),
        ),
        border: Border::default().rounded(RADIUS).width(1).color(edge),
        ..Default::default()
    });
    let mut middle = column![].align_x(Alignment::Center);
    if !people.is_empty() {
        middle = middle.push(
            container(column(tiles).spacing(GAP).align_x(Alignment::Center))
                .padding(Padding::ZERO.top(4).bottom(24)),
        );
    }
    let middle = middle
        .push(
            container(
                text(app.header.name.as_str())
                    .size(32)
                    .line_height(iced::Pixels(40.0))
                    .font(crate::fonts::SEMIBOLD)
                    .color(theme.strong())
                    .wrapping(text::Wrapping::None),
            )
            .padding([8, 0])
            .clip(true),
        )
        .push(
            text(who)
                .size(14)
                .line_height(iced::Pixels(18.0))
                .color(theme.text),
        )
        .push(Space::new().height(24))
        .push(button);
    let ground: Element<'_, Message> = match glow() {
        Some(handle) => iced::widget::image(handle)
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(iced::ContentFit::Cover)
            .into(),
        None => container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| fill(Color::BLACK))
            .into(),
    };
    stack![
        ground,
        Above::new(
            stack![
                container(middle).center(Length::Fill),
                container(header(app)).height(HEADER),
            ],
            0.0
        ),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// The call's left edge where its chat stands beside it.
pub(crate) fn chat_edge(app: &App) -> f32 {
    crate::conversation::themed_navigation(
        &app.layout,
        &app.theme,
        app.themes.package_layout(&app.theme.id),
        app.themes.chrome(&app.theme.id),
    )
}

/// A call with its channel's chat beside it, each in a line of its own.
pub(crate) fn beside(app: &App) -> Element<'_, Message> {
    let line = app.theme.border_subtle();
    // `radius` rounds the corners from the top left on; the line runs a
    // pixel past the sides it isn't drawn on.
    let framed = move |size: Size, radius: [f32; 4], left: f32| {
        crate::widgets::Overhang::new(
            container(Space::new())
                .width(size.width + left)
                .height(size.height + 1.0)
                .style(move |_| container::Style {
                    border: Border::default()
                        .rounded(crate::style::corners(radius))
                        .width(1)
                        .color(line),
                    ..Default::default()
                }),
            -left,
            0.0,
        )
    };
    let call = iced::widget::responsive(move |size| {
        stack![
            container(super::call_view(app)).padding(Padding::ZERO.right(1)),
            framed(size, [0.0, 8.0, 0.0, 0.0], 1.0),
        ]
        .into()
    });
    let chat = iced::widget::responsive(move |size| {
        stack![
            container(crate::conversation::chat_view(app)).padding(Padding {
                top: 1.0,
                left: 1.0,
                right: 1.0,
                bottom: 0.0,
            }),
            framed(size, [12.0, 0.0, 0.0, 0.0], 0.0),
        ]
        .into()
    })
    .width(CHAT);
    row![call, Space::new().width(BETWEEN), chat]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The header of a voice channel's chat beside its call: the channel, and
/// what closes it.
pub(crate) fn chat_header(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let line = row![
        container(app.look().glyph(Icon::ChatBubble, 20, theme.channel_read))
            .padding(Padding::ZERO.right(1)),
        container(
            text(app.header.name.as_str())
                .size(16)
                .line_height(iced::Pixels(20.0))
                .font(theme.header_font(MEDIUM))
                .color(theme.channel_white)
                .wrapping(text::Wrapping::None)
        )
        .width(Length::Fill)
        .clip(true),
        app.look()
            .face_button(
                app.look().glyph(Icon::X, 20, theme.muted),
                32.0,
                tr("Close"),
                Message::Side(crate::sidebar::Event::VoiceChat(false)),
            )
            .below(),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    container(line)
        .padding(Padding::ZERO.left(15).right(8))
        .width(Length::Fill)
        .height(crate::header::HEIGHT)
        .align_y(Alignment::Center)
        .into()
}

/// An icon alone, brighter under the pointer, its label in a tooltip.
fn bare_button<'a>(
    app: &'a App,
    icon: Icon,
    label: &'static str,
    below: bool,
    message: Message,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let face = crate::widgets::Hover::new(
        app.look().glyph(icon, 24, theme.secondary).boxed(24),
        app.look().glyph(icon, 24, theme.strong()).boxed(24),
    );
    iced::widget::tooltip(
        button(face)
            .padding(0)
            .width(24)
            .height(24)
            .on_press(message)
            .style(|_, _| button::Style::default()),
        controls::tip(theme, label),
        if below {
            iced::widget::tooltip::Position::Bottom
        } else {
            iced::widget::tooltip::Position::Top
        },
    )
    .gap(8)
    .into()
}

/// The controls under the tiles: Invite at the left, the call's own in the
/// middle, and at the right what's done to the large tile and full screen.
fn foot(app: &App, width: f32, focused: bool) -> Element<'_, Message> {
    let room = width - 2.0 * EDGE;
    let mut left = row![].align_y(Alignment::Center);
    if room > NO_INVITE && !app.header.direct {
        left = left.push(bare_button(
            app,
            Icon::UserPlus,
            tr("Invite to Voice"),
            false,
            Message::Call(Event::InviteToVoice),
        ));
    }
    let mut right = row![].spacing(EDGE).align_y(Alignment::Center);
    if focused && let Some(volume) = focused_volume(app) {
        right = right.push(volume);
    }
    let full = full_shown(app);
    right = right.push(bare_button(
        app,
        if full {
            Icon::FullscreenExit
        } else {
            Icon::FullscreenEnter
        },
        if full {
            tr("Exit Full Screen")
        } else {
            tr("Full Screen")
        },
        false,
        Message::Call(Event::Full(!full)),
    ));
    row![
        container(left).width(Length::Fill),
        controls_row(app, room),
        container(right).width(Length::Fill).align_x(Alignment::End),
    ]
    .height(controls::TRAY)
    .align_y(Alignment::Center)
    .into()
}

/// The large tile's volume: whose voice or stream it mutes.
fn focused_volume(app: &App) -> Option<Element<'_, Message>> {
    use yapfast_core::volume::{Kind, muted};
    let voice = &app.client.state().voice;
    let (id, kind) = match app.call.focus.as_ref()? {
        Focus::Person(id) => (id, Kind::Voice),
        Focus::Stream(id) => (id, Kind::Stream),
        Focus::OwnScreen => return None,
    };
    let person = voice
        .participants
        .iter()
        .find(|person| &person.id == id && !person.local)?;
    let off = muted(kind, &person.person);
    Some(bare_button(
        app,
        if off { Icon::VolumeOff } else { Icon::Volume },
        if off { tr("Unmute") } else { tr("Mute") },
        false,
        Message::Call(match kind {
            Kind::Stream => Event::ToggleStreamMute(person.person.clone()),
            _ => Event::ToggleVoiceMute(person.person.clone()),
        }),
    ))
}

/// The microphone and the camera in a tray, the share, Activities, the
/// soundboard and the rest in another, and a red button that leaves, or
/// stops the stream watched large.
fn controls_row<'a>(app: &'a App, room: f32) -> Element<'a, Message> {
    use controls::{TrayTone, tray, tray_button};
    let theme = &app.theme;
    let ctx = app.ctx();
    let voice = &app.client.state().voice;
    let ready = crate::call::voice_ready(voice);
    let when = |message: Message| ready.then_some(message);
    let blocked = voice.speaking_blocked();
    let mic_off = voice.muted || blocked;
    let glyph = |icon, tone: TrayTone, on: bool| {
        let ink = tone.ink(theme);
        app.look()
            .glyph(icon, 20, if on { ink } else { ink.scale_alpha(0.5) })
    };
    let pair = |main: Element<'a, Message>,
                popup,
                label: &'static str,
                tone,
                open: Option<Message>|
     -> iced::widget::Row<'a, Message> {
        row![
            ctx.popup_on_right_click(main, popup),
            ctx.spot(tray_button(
                app.look().glyph(
                    if app.call.popup == Some(popup) {
                        Icon::ChevronUp
                    } else {
                        Icon::ChevronDown
                    },
                    16,
                    TrayTone::Clear.ink(theme)
                ),
                label,
                tone,
                (false, true),
                true,
                theme,
                open,
            )),
        ]
        .spacing(1)
    };
    let mic_tone = if mic_off { TrayTone::Off } else { TrayTone::Clear };
    let mut first = row![pair(
        tray_button(
            app.look().device_glyph(
                if mic_off { Icon::MicOff } else { Icon::Mic },
                20,
                mic_tone.ink(theme),
                false,
            ),
            if blocked {
                tr("Speaking is restricted in this channel")
            } else if voice.muted {
                tr("Unmute")
            } else {
                tr("Mute")
            },
            mic_tone,
            (true, false),
            false,
            theme,
            (ready && !blocked).then_some(Message::Call(Event::Mute)),
        ),
        Popup::Input,
        tr("More Microphone Options"),
        mic_tone,
        when(Message::Call(Event::Open(Popup::Input))),
    )];
    let filming = voice.camera_phase != voice::CameraPhase::Off;
    let camera_tone = if filming { TrayTone::On } else { TrayTone::Clear };
    first = first.push(pair(
        tray_button(
            glyph(
                if filming { Icon::Video } else { Icon::VideoOff },
                camera_tone,
                ready && voice.can_film,
            ),
            if !voice.can_film {
                tr("Camera Unavailable")
            } else if voice.camera_phase == voice::CameraPhase::Starting {
                tr("Starting camera...")
            } else if filming {
                tr("Turn Off Camera")
            } else {
                tr("Turn On Camera")
            },
            camera_tone,
            (true, false),
            false,
            theme,
            (ready && voice.can_film).then_some(Message::Call(Event::Camera)),
        ),
        Popup::Camera,
        tr("Camera Options"),
        camera_tone,
        (ready && voice.can_film).then_some(Message::Call(Event::Open(Popup::Camera))),
    ));
    let mut all = row![tray(theme, first)]
        .spacing(12)
        .align_y(Alignment::Center);
    if room > MINIMAL {
        let mut second = row![];
        let sharing = voice.sharing.is_some();
        let can_share = super::can_share(ctx) || sharing;
        let share_tone = if sharing { TrayTone::On } else { TrayTone::Clear };
        let share = tray_button(
            glyph(Icon::ScreenShare, share_tone, ready && can_share),
            if sharing {
                tr("Stream Options")
            } else {
                tr("Share Your Screen")
            },
            share_tone,
            (true, true),
            false,
            theme,
            (ready && can_share).then_some(Message::Call(if sharing {
                Event::StreamSettings
            } else {
                Event::Open(Popup::Share)
            })),
        );
        second = second.push(ctx.popup_on_right_click(share, Popup::Share));
        // Discord's Activities run in its own client alone.
        second = second.push(tray_button(
            glyph(Icon::Apps, TrayTone::Clear, false),
            tr("Activities Unavailable"),
            TrayTone::Clear,
            (true, true),
            false,
            theme,
            None,
        ));
        if voice.soundboard.is_some() {
            second = second.push(ctx.popup_on_right_click(
                tray_button(
                    glyph(Icon::Soundboard, TrayTone::Clear, ready),
                    tr("Open Soundboard"),
                    TrayTone::Clear,
                    (true, true),
                    false,
                    theme,
                    when(Message::Call(Event::Open(Popup::Soundboard))),
                ),
                Popup::SoundboardVolume,
            ));
        }
        second = second.push(ctx.spot(tray_button(
            glyph(Icon::Ellipsis, TrayTone::Clear, ready),
            tr("More Options"),
            TrayTone::Clear,
            (true, true),
            false,
            theme,
            when(Message::Call(Event::Open(Popup::MoreOptions))),
        )));
        all = all.push(tray(theme, second));
    }
    #[cfg(feature = "plugins")]
    if let Some(plugins) = crate::plugin_slots::buttons(
        ctx,
        yapfast_core::plugins::slots::Slot::CallActions,
        voice.room.as_deref().unwrap_or_default(),
    ) {
        all = all.push(plugins);
    }
    // A stream watched large: the red button stops it, as Discord's.
    let watched = match &app.call.focus {
        Some(Focus::Stream(id)) => voice
            .watching
            .iter()
            .find(|watching| &watching.user == id)
            .map(|watching| watching.user.clone()),
        _ => None,
    };
    let leaving = voice.phase == voice::Phase::Leaving;
    let opacity = if leaving { 0.5 } else { 1.0 };
    let (rest, lit, line) = (
        theme.danger.scale_alpha(opacity),
        theme.danger_hover.scale_alpha(opacity),
        theme.border_muted(),
    );
    let (icon, label, message) = match watched {
        Some(id) => (
            Icon::ScreenShareOff,
            tr("Stop Watching"),
            Event::StopWatching(id),
        ),
        None => (Icon::PhoneOff, tr("Disconnect"), Event::Leave),
    };
    let leave = button(
        app.look()
            .glyph(icon, 20, theme.on_danger)
            .boxed(Length::Fill),
    )
    .width(66)
    .height(controls::TRAY)
    .padding(0)
    .on_press_maybe((!leaving).then_some(Message::Call(message)))
    .style(move |_, status| button::Style {
        background: Some(if controls::lights(status) { lit } else { rest }.into()),
        border: Border::default().rounded(12).width(1).color(line),
        ..Default::default()
    });
    all.push(
        iced::widget::tooltip(
            leave,
            controls::tip(theme, label),
            iced::widget::tooltip::Position::Top,
        )
        .gap(8),
    )
    .into()
}

// ---------------------------------------------------------------------------
// A DM's call

/// A DM's call while nobody films or shares: how tall it stands over the
/// messages, its two lines apart, and how short one with tiles gets.
const DM_CALL: f32 = 239.0;
const DM_TILES: f32 = 284.0;

/// Whether a DM's call this account is in shows its tiles: someone in it
/// films or shares their screen.
fn dm_tiles(app: &App) -> bool {
    let voice = &app.client.state().voice;
    super::voice_here(app)
        && (voice.sharing.is_some()
            || voice
                .participants
                .iter()
                .any(|person| person.streaming || camera_shown(app, person)))
}

/// How tall a DM's call is in `room` px of conversation, without its lines.
pub(crate) fn dm_height(app: &App, room: f32) -> f32 {
    if dm_tiles(app) {
        (room / 2.0).round().max(DM_TILES)
    } else {
        DM_CALL
    }
}

/// A DM's call over its messages, the conversation's header at its top: the
/// faces of who is in it or rung, or its tiles, and the controls, or what
/// joins it.
pub(crate) fn dm<'a>(
    app: &'a App,
    room: &'a yapfast_core::chat::ChatRoom,
    height: f32,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let line = theme.border_subtle();
    let body: Element<'a, Message> = if dm_tiles(app) {
        if full_shown(app) {
            Space::new().width(Length::Fill).height(Length::Fill).into()
        } else {
            view(app)
        }
    } else {
        let here = super::voice_here(app);
        let mut faces = row![].spacing(16).align_y(Alignment::Center);
        if here {
            for person in &app.client.state().voice.participants {
                faces = faces.push(call_face(
                    app,
                    person.avatar.as_deref(),
                    shown_name(app, person),
                    listed(app, &person.person).and_then(|listed| listed.decoration.as_deref()),
                    speaking(person),
                    person.deafened.then_some(Icon::HeadphoneOff).or((person.muted
                        || person.speaking_blocked)
                        .then_some(Icon::MicOff)),
                    false,
                ));
            }
        } else {
            for person in &room.people {
                faces = faces.push(call_face(
                    app,
                    person.avatar.as_deref(),
                    &person.name,
                    person.decoration.as_deref(),
                    false,
                    person.deafened.then_some(Icon::HeadphoneOff).or((person.muted
                        || person.speaking_blocked)
                        .then_some(Icon::MicOff)),
                    false,
                ));
            }
        }
        for person in &room.ringing {
            faces = faces.push(call_face(
                app,
                person.avatar.as_deref(),
                &person.name,
                person.decoration.as_deref(),
                false,
                None,
                true,
            ));
        }
        let controls = iced::widget::responsive(move |size| {
            container(if here {
                controls_row(app, size.width)
            } else {
                join_row(app, room)
            })
            .center_x(Length::Fill)
            .into()
        })
        .height(controls::TRAY);
        stack![
            container(faces).center(Length::Fill),
            column![
                crate::header::view(app.ctx()),
                Space::new().height(Length::Fill),
                container(controls).padding(Padding {
                    top: 0.0,
                    bottom: EDGE,
                    left: EDGE,
                    right: EDGE,
                }),
            ],
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };
    column![
        controls::bar(line, Length::Fill, 1),
        container(body)
            .width(Length::Fill)
            .height(height)
            .style(|_| fill(Color::BLACK)),
        controls::bar(line, Length::Fill, 1),
    ]
    .into()
}

/// Someone's face in a DM's call: ringed while they talk, their mark in a
/// red disc at its foot, faint under a ring that spreads while they're rung.
fn call_face<'a>(
    app: &'a App,
    avatar: Option<&'a str>,
    name: &'a str,
    decoration: Option<&'a str>,
    talks: bool,
    mark: Option<Icon>,
    rings: bool,
) -> Element<'a, Message> {
    let ctx = app.ctx();
    let decoration = app.client.state().cosmetics.decoration(decoration);
    let face = ctx.face(
        Face::new(avatar, name, FACE)
            .decoration(decoration, talks)
            .animate(talks)
            .opacity(if rings { 0.3 } else { 1.0 }),
    );
    let mut layers = stack![glide::ring(
        face,
        (talks && mark.is_none()).then_some(SPEAKING),
        Color::BLACK,
        RING,
        FACE / 2.0,
    )]
    .width(FACE)
    .height(FACE);
    if let Some(mark) = mark {
        // Cut out of the face by a ring of the black behind it.
        let disc = container(
            container(app.look().glyph(mark, 16, Color::WHITE))
                .center(24)
                .style(|_| rounded(crate::style::hex(0xda_373c), 12)),
        )
        .center(32)
        .style(|_| rounded(Color::BLACK, 16));
        layers = layers.push(
            pin(crate::widgets::Overhang::new(disc, 0.0, 0.0)).x(FACE - 28.0).y(FACE - 28.0),
        );
    }
    if rings {
        return crate::call::dm::Ringing::new(layers, !app.layout.reduced_motion()).into();
    }
    layers.into()
}

/// What joins a DM's call this account isn't in: with the camera or without,
/// and what turns it down while it rings.
fn join_row<'a>(app: &'a App, room: &'a yapfast_core::chat::ChatRoom) -> Element<'a, Message> {
    let theme = &app.theme;
    let can_join = app.client.state().can_join_voice(&room.id);
    let line = theme.border_muted();
    let wide = |icon, label: &'static str, rest: Color, lit: Color, message: Option<Message>| {
        let opacity = if message.is_some() { 1.0 } else { 0.5 };
        let (rest, lit) = (rest.scale_alpha(opacity), lit.scale_alpha(opacity));
        iced::widget::tooltip(
            button(
                app.look()
                    .glyph(icon, 20, Color::WHITE)
                    .boxed(Length::Fill),
            )
            .width(66)
            .height(controls::TRAY)
            .padding(0)
            .on_press_maybe(message)
            .style(move |_, status| button::Style {
                background: Some(if controls::lights(status) { lit } else { rest }.into()),
                border: Border::default().rounded(12).width(1).color(line),
                ..Default::default()
            }),
            controls::tip(theme, label),
            iced::widget::tooltip::Position::Top,
        )
        .gap(8)
    };
    let mut line_of = row![
        wide(
            Icon::Video,
            tr("Join Video Call"),
            SPEAKING,
            SPEAKING,
            can_join.then_some(Message::Call(Event::Start(true))),
        ),
        wide(
            Icon::Phone,
            tr("Join Voice Call"),
            SPEAKING,
            SPEAKING,
            can_join.then(|| Message::Call(Event::Answer(room.id.clone(), true))),
        ),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if room.incoming {
        line_of = line_of.push(wide(
            Icon::PhoneOff,
            tr("Decline"),
            theme.danger,
            theme.danger_hover,
            Some(Message::Call(Event::Answer(room.id.clone(), false))),
        ));
    }
    line_of.into()
}

// ---------------------------------------------------------------------------
// A tile

/// What fills a tile, and what it says of itself.
struct Told<'a> {
    content: Element<'a, Message>,
    ground: Color,
    /// The one mark that stays while the pointer rests, and the one only the
    /// name has.
    mark: Option<Icon>,
    kind: Option<Icon>,
    name: &'a str,
    font: iced::Font,
    /// Over the tile's middle: what a click on it does.
    offer: Option<Element<'a, Message>>,
    /// At its bottom right while it's pointed at, and at its top right.
    buttons: Vec<Element<'a, Message>>,
    corner: Vec<Element<'a, Message>>,
    ring: bool,
    press: Message,
    /// Who its menu is about.
    person: Option<String>,
}

fn tile(
    app: &App,
    place: usize,
    slot: Slot,
    size: Size,
    part: Part,
    awake: bool,
) -> Element<'_, Message> {
    let theme = &app.theme;
    let voice = &app.client.state().voice;
    let radius = match part {
        Part::Large { square: true } => 0.0,
        _ => RADIUS,
    };
    let is_large = matches!(part, Part::Large { .. });
    let pointed = app.call.pointed == Some(place);
    let told = match slot {
        Slot::OwnScreen => own_screen(app, size, is_large, radius),
        Slot::Stream(index) => stream(app, &voice.participants[index], size, is_large, radius),
        Slot::Person(index) => {
            let mut told = person(app, &voice.participants[index], size, radius, pointed);
            if is_large {
                told.buttons.clear();
            }
            told
        }
    };
    let compact = size.width <= COMPACT;
    let inset = if compact { 4.0 } else { 12.0 };
    let mut over = stack![].width(size.width).height(size.height);
    if let Some(offer) = told.offer {
        over = over.push(container(offer).center(Length::Fill));
    }
    if size.width > BARE {
        let chip = chip(
            app,
            told.mark,
            told.kind.filter(|_| awake),
            awake.then_some((told.name, told.font)),
            compact,
            size.width - 2.0 * inset,
        );
        if let Some(chip) = chip {
            over = over.push(
                container(chip)
                    .padding(inset)
                    .width(size.width)
                    .height(size.height)
                    .align_y(Alignment::End),
            );
        }
        if awake && pointed && !told.buttons.is_empty() && size.width > NO_BUTTONS {
            over = over.push(
                container(row(told.buttons).spacing(4))
                    .padding(inset)
                    .width(size.width)
                    .height(size.height)
                    .align_x(Alignment::End)
                    .align_y(Alignment::End),
            );
        }
        if awake && !told.corner.is_empty() && !compact {
            over = over.push(
                container(row(told.corner).spacing(8).align_y(Alignment::Center))
                    .padding(8)
                    .width(size.width)
                    .align_x(Alignment::End),
            );
        }
    }
    if part == (Part::Strip { chosen: true }) {
        over = over.push(
            container(app.look().glyph(Icon::PhonePlain, 32, Color::WHITE))
                .center(Length::Fill)
                .style(move |_| rounded(Color { a: 0.6, ..Color::BLACK }, RADIUS)),
        );
    }
    let ring = glide::ring(
        Space::new().width(size.width).height(size.height),
        told.ring.then_some(SPEAKING),
        Color::BLACK,
        RING,
        radius,
    );
    let ground = told.ground;
    let face = container(stack![
        told.content,
        Above::new(stack![over, ring], 0.0)
    ])
    .width(size.width)
    .height(size.height)
    .clip(true)
    .style(move |_| rounded(ground, radius));
    let press = match part {
        Part::Grid | Part::Strip { chosen: false } => told.press,
        _ => Message::Call(Event::Focus(None)),
    };
    let mut area = mouse_area(face)
        .on_press(press)
        .on_enter(Message::Call(Event::Point(place, true)))
        .on_exit(Message::Call(Event::Point(place, false)))
        .interaction(iced::mouse::Interaction::Pointer);
    if is_large {
        area = area.on_double_click(Message::Call(Event::Full(!full_shown(app))));
    }
    match (told.person, voice.room.clone()) {
        (Some(user), Some(room)) => {
            let out = popped(app);
            let popped = call_stage(app).without(&out).tile_of(slot);
            RightPress::new(area, move |at| {
                Message::Call(Event::TileMenu(
                    room.clone(),
                    user.clone(),
                    popped.clone(),
                    at,
                ))
            })
            .into()
        }
        _ => area.into(),
    }
}

/// The frames' corners on the black behind them.
fn corners(radius: f32) -> Option<(u32, u32)> {
    (radius > 0.0).then_some((radius as u32, 0))
}

fn own_screen(app: &App, size: Size, large: bool, radius: f32) -> Told<'_> {
    let voice = &app.client.state().voice;
    let sharing = voice.sharing.as_ref();
    let live = sharing.is_some_and(|sharing| sharing.phase == SharePhase::Live);
    let own = voice.participants.iter().find(|person| person.local);
    let content = stream_frame(app, OWN_SCREEN, corners(radius), large, large)
        .unwrap_or_else(|| own_screen_note(app, size.height));
    let content = if live && !app.shell.focused && !app.call.hide_own_screen {
        paused_share_preview(content)
    } else {
        content
    };
    let mut corner = Vec::new();
    corner.extend(sharing.and_then(|sharing| stream_viewers(app, &sharing.viewers, None)));
    if live {
        corner.push(controls::live_pill(&app.theme, None));
    }
    Told {
        content,
        ground: STREAM_GROUND,
        mark: None,
        kind: Some(Icon::Screen),
        name: own.map_or(tr("Your screen"), |person| shown_name(app, person)),
        font: own.map_or(REGULAR, |person| call_style(app, &person.person, 400)),
        offer: None,
        buttons: Vec::new(),
        corner,
        ring: false,
        press: focus_on(app, &Focus::OwnScreen),
        person: own.map(|person| person.id.clone()),
    }
}

fn stream<'a>(
    app: &'a App,
    person: &'a Participant,
    size: Size,
    large: bool,
    radius: f32,
) -> Told<'a> {
    let voice = &app.client.state().voice;
    let watching = voice
        .watching
        .iter()
        .find(|watching| watching.user == person.id);
    let mut corner = Vec::new();
    let mut buttons = Vec::new();
    let (content, offer, press) = match watching {
        Some(watching) => {
            corner.extend(stream_viewers(app, &watching.viewers, Some(&watching.user)));
            corner.push(controls::live_pill(&app.theme, None));
            let framed = stream_frame(app, &stream_key(&person.id), corners(radius), large, large);
            if large && framed.is_some() {
                buttons.push(zoom_controls(app, app.call.stream_zoom, None));
            } else if !large {
                buttons.push(overlay_icon(
                    app,
                    Icon::ScreenShareOff,
                    tr("Stop Watching"),
                    Message::Call(Event::StopWatching(person.id.clone())),
                ));
            }
            (
                framed.unwrap_or_else(|| {
                    crate::tile::note(app.look(), None, watch_status(app, watching))
                }),
                None,
                focus_on(app, &Focus::Stream(person.id.clone())),
            )
        }
        None => {
            let watch = Message::Call(Event::Watch(person.id.clone()));
            let mut offer = row![overlay_button(app, tr("Watch Stream"), watch.clone())].spacing(8);
            if !voice.watching.is_empty() && size.width > COMPACT {
                offer = offer.push(overlay_icon(
                    app,
                    Icon::EyePlus,
                    tr("Start watching multiple streams"),
                    Message::Call(Event::WatchAlongside(person.id.clone())),
                ));
            }
            let cover = Pic::new(cover(app, size), size).radius(radius);
            (cover.into(), Some(offer.into()), watch)
        }
    };
    Told {
        content,
        ground: STREAM_GROUND,
        mark: None,
        kind: Some(Icon::Screen),
        name: shown_name(app, person),
        font: call_style(app, &person.person, 400),
        offer,
        buttons,
        corner,
        ring: false,
        press,
        person: Some(person.id.clone()),
    }
}

fn person<'a>(
    app: &'a App,
    person: &'a Participant,
    size: Size,
    radius: f32,
    pointed: bool,
) -> Told<'a> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let name = shown_name(app, person);
    let filmed = camera_shown(app, person)
        .then(|| frame(app, &person.id, corners(radius)))
        .flatten();
    let talks = speaking(person);
    let (content, ground) = match filmed {
        Some(filmed) => (filmed, STREAM_GROUND),
        None => {
            let side = FACE.min((size.height * 0.7).round());
            let state = app.client.state();
            let decoration = listed(app, &person.person)
                .and_then(|listed| state.cosmetics.decoration(listed.decoration.as_deref()));
            let face = Face::new(person.avatar.as_deref(), name, side)
                .decoration(decoration, pointed || talks)
                .animate(pointed || talks)
                .opacity(if person.connected { 1.0 } else { 0.5 });
            let ground = person
                .avatar
                .as_deref()
                .and_then(|url| ctx.avatar_colour(url))
                .map_or(theme.surface_higher(), crate::style::hex);
            (
                container(ctx.face(face)).center(Length::Fill).into(),
                ground,
            )
        }
    };
    let mark = if person.deafened {
        Some(Icon::HeadphoneOff)
    } else if person.speaking_blocked || person.muted {
        Some(Icon::MicOff)
    } else {
        None
    };
    let mut buttons = Vec::new();
    if !person.local
        && let Some(room) = app.client.state().voice.room.clone()
    {
        buttons.push(overlay_icon(
            app,
            Icon::Ellipsis,
            tr("More Options"),
            Message::Call(Event::TileMore(room, person.id.clone())),
        ));
    }
    let mut corner = Vec::new();
    if person.local && app.client.state().voice.camera_phase == voice::CameraPhase::Starting {
        corner.push(
            text(tr("Starting camera..."))
                .size(14)
                .color(NOTE)
                .into(),
        );
    }
    Told {
        content,
        ground,
        mark,
        kind: None,
        name,
        font: call_style(app, &person.person, 400),
        offer: None,
        buttons,
        corner,
        ring: talks,
        press: focus_on(app, &Focus::Person(person.id.clone())),
        person: Some(person.id.clone()),
    }
}

/// Who `person` is in the call's channel, as its list has them: their
/// decoration and their name's style.
pub(super) fn listed<'a>(
    app: &'a App,
    person: &str,
) -> Option<&'a yapfast_core::chat::VoicePerson> {
    let state = app.client.state();
    let room = state.voice.room.as_deref()?;
    state
        .rooms
        .iter()
        .find(|listed| listed.id == room)?
        .people
        .iter()
        .find(|listed| listed.id == person)
}

fn shown_name<'a>(app: &'a App, person: &'a Participant) -> &'a str {
    app.layout
        .display_name(app.client.state(), &person.person, &person.user)
}

fn focus_on(app: &App, focus: &Focus) -> Message {
    let out = popped(app);
    match call_stage(app).without(&out).slot(focus) {
        Some(place) => Message::Call(Event::Focus(Some(place))),
        None => Message::Nothing,
    }
}

/// Whose tile it is, at its foot: their mark, a stream's screen, and the
/// name. None when there's nothing to say.
fn chip<'a>(
    app: &'a App,
    mark: Option<Icon>,
    kind: Option<Icon>,
    name: Option<(&'a str, iced::Font)>,
    compact: bool,
    room: f32,
) -> Option<Element<'a, Message>> {
    if mark.is_none() && kind.is_none() && name.is_none() {
        return None;
    }
    let mut face = row![].spacing(4).align_y(Alignment::Center);
    for icon in mark.into_iter().chain(kind) {
        face = face.push(app.look().glyph(icon, 16, Color::WHITE));
    }
    if let Some((name, font)) = name {
        let (size, line) = if compact { (14, 18.0) } else { (16, 20.0) };
        face = face.push(
            app.ctx().cover(
                crate::privacy::Detail::DisplayNames,
                crate::elide::elide(name)
                    .font(font)
                    .size(size as f32)
                    .line_height(line)
                    .color(Color::WHITE)
                    .shrink(),
            ),
        );
    }
    Some(
        container(face)
            .padding([6, 8])
            .height(32)
            .max_width(room.max(0.0))
            .align_y(Alignment::Center)
            .style(|_| rounded(OVERLAY, RADIUS))
            .into(),
    )
}

fn overlay_style(line: Color) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(
            if controls::lights(status) {
                OVERLAY_LIT
            } else {
                OVERLAY
            }
            .into(),
        ),
        border: Border::default().rounded(RADIUS).width(1).color(line),
        ..Default::default()
    }
}

/// A button over a tile, in its words.
fn overlay_button<'a>(app: &'a App, label: &'static str, message: Message) -> Element<'a, Message> {
    button(
        container(
            text(label)
                .size(16)
                .line_height(iced::Pixels(20.0))
                .font(MEDIUM)
                .color(Color::WHITE)
                .wrapping(text::Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .padding([0, 16])
    .height(40)
    .on_press(message)
    .style(overlay_style(app.theme.border_muted()))
    .into()
}

/// A small one with an icon, its label in a tooltip.
fn overlay_icon<'a>(
    app: &'a App,
    icon: Icon,
    label: &'static str,
    message: Message,
) -> Element<'a, Message> {
    iced::widget::tooltip(
        button(app.look().glyph(icon, 16, Color::WHITE).boxed(Length::Fill))
            .padding(0)
            .width(32)
            .height(32)
            .on_press(message)
            .style(overlay_style(app.theme.border_muted())),
        controls::tip(&app.theme, label),
        iced::widget::tooltip::Position::Top,
    )
    .gap(8)
    .into()
}

/// Discord's picture for a stream not watched yet, drawn at `size` in the
/// window's own pixels and kept until another size is asked for.
fn cover(app: &App, size: Size) -> iced::advanced::image::Handle {
    use std::cell::RefCell;
    thread_local! {
        static DRAWN: RefCell<Vec<((u32, u32), iced::advanced::image::Handle)>> =
            const { RefCell::new(Vec::new()) };
    }
    let scale = app.device_scale();
    let pixels = (
        (size.width * scale).round().max(1.0) as u32,
        (size.height * scale).round().max(1.0) as u32,
    );
    DRAWN.with_borrow_mut(|drawn| {
        if let Some((_, handle)) = drawn.iter().find(|(at, _)| *at == pixels) {
            return handle.clone();
        }
        // The grid's, the large tile's and the strip's.
        if drawn.len() >= 3 {
            drawn.remove(0);
        }
        let art = include_str!("../../../../../assets/images/stream-cover.svg");
        let handle = crate::canvas::handle(crate::canvas::svg_fitted(art, pixels.0, pixels.1));
        drawn.push((pixels, handle.clone()));
        handle
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Discord's own boxes, read off its web client at three sizes.
    #[test]
    fn the_grid_is_discords() {
        let (tiles, height) = grid(5, Size::new(1064.0, 867.0));
        assert_eq!(height, 867.0);
        assert_eq!(tiles[0].width, 428.0);
        assert_eq!((tiles[0].x, tiles[1].x), (100.0, 536.0));
        assert_eq!(tiles[4].x, 318.0, "the last row is centred");
        let (tiles, _) = grid(5, Size::new(1048.0, 716.0));
        assert_eq!(tiles[0].width, 338.0);
        assert_eq!((tiles[0].x, tiles[0].y), (9.0, 160.0));
        assert_eq!((tiles[3].x, tiles[3].y), (182.0, 358.0));
        let (tiles, _) = grid(5, Size::new(575.0, 867.0));
        assert_eq!(tiles[0].width, 275.0);
    }

    #[test]
    fn a_large_tile_stands_over_its_strip() {
        let size = Size::new(1064.0, 867.0);
        let big = large(size, true);
        assert_eq!((big.x, big.y), (10.0, 80.0));
        assert_eq!((big.width, big.height), (1044.0, 587.0));
        let strip = strip(&[0, 1, 2, 3, 4], size.width, big.y + big.height);
        assert_eq!(strip.len(), 5);
        assert_eq!(strip[0].1.y, 675.0);
        assert_eq!((strip[0].1.width, strip[0].1.height), (195.0, 112.0));
        assert!((strip[0].1.x - 28.5).abs() <= 0.5);
    }

    #[test]
    fn a_large_call_scrolls() {
        let (tiles, height) = grid(60, Size::new(800.0, 600.0));
        assert_eq!(tiles.len(), 60);
        assert!(height > 600.0);
        assert!(tiles[59].y + tiles[59].height <= height);
    }
}
