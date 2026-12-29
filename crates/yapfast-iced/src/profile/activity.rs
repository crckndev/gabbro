//! One of someone's activities on their profile, as Discord's client lays
//! its card out: a heading, the picture with the small one at its corner,
//! the title and up to two lines, then small lines with an icon (the
//! party, an episode, how long it's run) or a song's bar.

use iced::{
    Alignment, Color, Element, Length, Point, Rectangle, Size,
    widget::{Space, button, column, container, row, stack, text},
};

use super::look::{ActivityLook, Inks, clock, timer};
use crate::{
    app::Message,
    controls::{Kind, action, ink_style},
    elide::elide,
    fonts::{MEDIUM, SEMIBOLD},
    looks::Status,
    people::StatusInk,
    pictures::Icon,
    style::rounded,
    widgets::Pic,
};
use yapfast_core::i18n::tr;

/// The picture and the small one at its corner: 60 and 24 on a card, 100
/// and 32 on the full profile, as Discord's `size-60` and `size-100`.
/// Whether the theme dresses activity cards (its content follows the
/// theme): its accent fills a song's bar and its card shape rounds the art.
fn activity_themed(ctx: crate::ctx::Ctx<'_>) -> bool {
    ctx.themes
        .content(
            &ctx.look.theme.id,
            ctx.layout.theme_content.contains(&ctx.look.theme.id),
        )
        .is_some_and(|c| c.activity == yapfast_core::themes::content::Follow::Theme)
}

fn sizes(big: bool) -> (f32, f32) {
    if big { (100.0, 32.0) } else { (60.0, 24.0) }
}

/// Now, in Unix seconds, as the activities' times count.
fn now_seconds() -> u64 {
    yapfast_core::clock::now_ms() / 1000
}

/// A song's bar: its `track` across `bounds`, `share` of it filled with
/// `ink`, both round at their ends.
fn progress(
    renderer: &mut crate::widgets::Renderer,
    bounds: Rectangle,
    share: f32,
    track: Color,
    ink: Color,
) {
    use iced::advanced::{Renderer as _, renderer::Quad};
    let round = crate::style::round(bounds.height / 2.0);
    renderer.fill_quad(
        Quad {
            bounds,
            border: round,
            ..Default::default()
        },
        track,
    );
    let width = bounds.width * share.clamp(0.0, 1.0);
    if width > 0.0 {
        renderer.fill_quad(
            Quad {
                bounds: Rectangle { width, ..bounds },
                border: round,
                ..Default::default()
            },
            ink,
        );
    }
}

/// An activity's card; its times move as the clock does. `big` is the
/// full profile's, with the larger picture; `bot` leaves the picture out,
/// as Discord does on a bot's card.
pub fn activity_card_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    activity: &'a ActivityLook,
    inks: &Inks,
    menu: Option<bool>,
    big: bool,
    bot: bool,
) -> Element<'a, Message> {
    card_view(ctx, activity, inks, menu, big, bot)
}

/// The account menu uses the same card as a profile, without its menu:
/// the time runs in green beside the kind's icon there too.
pub fn account_activity_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    activity: &'a ActivityLook,
    inks: &Inks,
) -> Element<'a, Message> {
    card_view(ctx, activity, inks, None, false, false)
}

fn card_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    activity: &'a ActivityLook,
    inks: &Inks,
    menu: Option<bool>,
    big: bool,
    bot: bool,
) -> Element<'a, Message> {
    // The heading ends with "…" short of the more button, never under it.
    let mut head = row![
        container(
            elide(activity.heading.as_str())
                .size(12)
                .line_height(16.0)
                .font(MEDIUM)
                .color(inks.strong)
        )
        .width(Length::Fill)
    ]
    .spacing(4)
    .height(16)
    .align_y(Alignment::Center);
    // Discord's more menu, on anyone's card but a bot's; on one's own
    // game it offers its privacy too.
    if let Some(own) = menu {
        let face = ctx.look.glyph(Icon::Ellipsis, 16, inks.link);
        head = head.push(ctx.look.face_button(
            face,
            20.0,
            tr("More"),
            Message::Profile(super::Event::ActivityMenu(own && activity.game)),
        ));
    }
    let mut card = column![head].spacing(8);
    let mut body = row![]
        .spacing(if big { 12 } else { 8 })
        .align_y(Alignment::Center);
    if !bot {
        body = body.push(activity_art(
            ctx,
            activity.large.as_deref(),
            activity.small.as_deref(),
            inks,
            big,
        ));
    }
    // The lines stand together, the small ones 4 px under them.
    let mut lines = column![].width(Length::Fill);
    let title: Element<'a, Message> = match &activity.link {
        // A song's title opens its page, as in Discord.
        Some(link) => button(
            elide(activity.name.as_str())
                .size(14)
                .font(SEMIBOLD)
                .color(inks.ink),
        )
        .padding(0)
        .on_press(Message::Link(link.clone(), Point::ORIGIN))
        .style(ink_style(inks.ink, ctx.look.theme.link))
        .into(),
        None => {
            let status = Status {
                words: activity.name.clone(),
                emoji: activity.name_emoji.clone(),
                ..Status::default()
            };
            ctx.status_line(status, StatusInk::words(14.0, SEMIBOLD, inks.ink))
        }
    };
    lines = lines.push(title);
    for line in &activity.lines {
        lines = lines.push(
            elide(line.as_str())
                .size(12)
                .line_height(16.0)
                .color(inks.ink),
        );
    }
    // The small lines, each with its icon: the party, the episode, then
    // how long it's run in the online green.
    let green = inks.live;
    let small =
        |icon: Icon, color: Color| ctx.look.icons.coloured(icon, 12, crate::theme::rgb(color));
    let mut chips = row![].spacing(8).align_y(Alignment::Center);
    let mut any = false;
    for (icon, words) in [
        (Icon::Users, &activity.party),
        (Icon::Tv, &activity.episode),
    ] {
        if let Some(words) = words {
            any = true;
            chips = chips.push(
                row![
                    Pic::square(small(icon, inks.ink2), 12.0),
                    elide(words.as_str()).size(12).color(inks.ink2)
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
    }
    // Its times move by themselves, each second: no message, no view.
    let second = std::time::Duration::from_secs(1);
    if let Some(since) = activity.since {
        any = true;
        let until = activity.until;
        let icon = Icon::activity(activity.icon).unwrap_or(Icon::Gamepad);
        chips = chips.push(
            row![
                Pic::square(small(icon, green), 12.0),
                crate::widgets::live_text(second, move || {
                    let now = until.map_or(now_seconds(), |until| now_seconds().min(until));
                    timer(now.saturating_sub(since))
                })
                .size(12)
                .color(green),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    if any {
        lines = lines.push(container(chips).padding(iced::Padding::ZERO.top(4)));
    }
    // A song or show with its start and end shows how far it's got on a
    // bar, with how long it is either side.
    if let Some((start, end)) = activity.bar {
        let length = end - start;
        let played = move || now_seconds().saturating_sub(start).min(length);
        let track = Color {
            a: if inks.themed { 0.2 } else { 0.12 },
            ..inks.ink
        };
        let ink = if activity_themed(ctx) {
            ctx.look.theme.accent
        } else {
            inks.ink
        };
        let filled = crate::widgets::gauge(second, move |renderer, bounds| {
            let share = played() as f32 / length.max(1) as f32;
            progress(renderer, bounds, share, track, ink);
        })
        .height(2);
        lines = lines.push(
            row![
                crate::widgets::live_text(second, move || clock(played()))
                    .size(12)
                    .font(iced::Font::MONOSPACE)
                    .color(inks.ink2),
                filled,
                text(clock(length))
                    .size(12)
                    .font(iced::Font::MONOSPACE)
                    .color(inks.ink2),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    body = body.push(lines);
    card = card.push(body);
    if let Some(url) = &activity.url
        && menu != Some(true)
    {
        card = card.push(
            action(
                ctx.look.theme,
                tr("Watch"),
                Kind::Plain,
                Some(Message::Link(url.clone(), Point::ORIGIN)),
            )
            .small(),
        );
    }
    // Its Rich Presence buttons, each opening its address once asked.
    for (label, press) in &activity.buttons {
        card = card.push(
            action(
                ctx.look.theme,
                label.as_str(),
                Kind::Plain,
                Some(Message::Profile(super::Event::ActivityButton(
                    press.clone(),
                ))),
            )
            .small(),
        );
    }
    card.into()
}

/// The picture, or a plain square when there's none, with the small one
/// on a ring of the card's ground at its lower corner, overhanging it by
/// 4 px as Discord's does.
fn activity_art<'a>(
    ctx: crate::ctx::Ctx<'a>,
    large: Option<&str>,
    small: Option<&str>,
    inks: &Inks,
    big: bool,
) -> Element<'a, Message> {
    let (side, small_side) = sizes(big);
    let ring = small_side + 4.0;
    let ring_at = side + 4.0 - ring;
    // The square under the picture, and all there is without one: the
    // field's shade, which stands apart from the card's tile.
    let under = inks.field;
    let themed = activity_themed(ctx);
    let radius = if themed {
        ctx.look.theme.surface_radius("card", 8.0)
    } else {
        8.0
    };
    let border = if themed {
        ctx.look
            .theme
            .surface_border("card", 8.0, 0.0, Color::TRANSPARENT)
    } else {
        crate::style::round(radius)
    };
    let mut pictures = stack![
        container(Space::new())
            .width(side)
            .height(side)
            .style(move |_| iced::widget::container::Style {
                background: Some(under.into()),
                border,
                ..Default::default()
            })
    ];
    let size = Size::new(side, side);
    let at = Rectangle::with_size(size);
    if let Some(picture) = large.and_then(|url| art_picture(ctx, url, size, at, radius)) {
        pictures = pictures.push(picture);
    }
    let mut outer = side;
    if let Some(small) = small {
        outer = ring_at + ring;
        let ground = inks.ground;
        pictures = pictures.push(crate::controls::placed(
            container(Space::new())
                .width(ring)
                .height(ring)
                .style(move |_| rounded(ground, ring / 2.0)),
            ring_at,
            ring_at,
        ));
        let inset = ring_at + 2.0;
        let at = Rectangle::new(Point::new(inset, inset), Size::new(small_side, small_side));
        if let Some(picture) =
            art_picture(ctx, small, Size::new(outer, outer), at, small_side / 2.0)
        {
            pictures = pictures.push(picture);
        }
    }
    container(pictures).width(outer).height(outer).into()
}

/// One of the card's pictures, drawn at `at` within `size`: playing when it
/// moves, its still showing until the first frame.
fn art_picture<'a>(
    ctx: crate::ctx::Ctx<'a>,
    url: &str,
    size: Size,
    at: Rectangle,
    radius: f32,
) -> Option<Element<'a, Message>> {
    let still = ctx.picture(url, at.width as u32, at.height as u32, true);
    if let Some(moving) = ctx.moving(url, size, at, true) {
        return Some(moving.radius(radius).still(still).into());
    }
    Some(Pic::new(still?, size).at(at).radius(radius).into())
}

/// What a voice channel's cards say of it: the channel, its server, and who's
/// there.
struct Voice<'a> {
    room: &'a str,
    channel: &'a str,
    server: &'a str,
    icon: Option<&'a str>,
    people: Vec<&'a yapfast_core::chat::VoicePerson>,
    streaming: bool,
    may_join: bool,
}

impl<'a> Voice<'a> {
    /// The channel `person` is in, if this account can see it.
    fn of(ctx: crate::ctx::Ctx<'a>, person: &str) -> Option<Self> {
        let state = ctx.state;
        let (room, channel, server) = crate::people::voice_spot(state, person)?;
        let listed = state.rooms.iter().find(|listed| listed.id == room);
        let people: Vec<&yapfast_core::chat::VoicePerson> = listed
            .map(|listed| listed.people.iter().collect())
            .unwrap_or_default();
        Some(Self {
            room,
            channel,
            server,
            icon: state
                .servers
                .iter()
                .find(|known| known.channels.iter().any(|listed| listed == room))
                .and_then(|server| server.icon.as_deref()),
            streaming: people
                .iter()
                .any(|listed| listed.id == person && listed.streaming),
            people,
            may_join: !listed.is_some_and(|listed| listed.join_locked),
        })
    }

    /// The button under a card: Join Voice, or Open Voice once this account
    /// is in it; none for a channel it may not join, or on its own card.
    fn join(&self, ctx: crate::ctx::Ctx<'a>, own: bool) -> Option<Element<'a, Message>> {
        if !self.may_join || own {
            return None;
        }
        let here = ctx.state.voice.room.as_deref() == Some(self.room);
        let (label, press) = if here {
            (
                tr("Open Voice"),
                Message::Side(crate::sidebar::Event::Open(self.room.to_owned())),
            )
        } else {
            (
                tr("Join Voice"),
                Message::Call(crate::call::Event::Join(self.room.to_owned())),
            )
        };
        Some(
            container(
                action(ctx.look.theme, label, Kind::Plain, Some(press))
                    .small()
                    .wide(32.0),
            )
            .padding(iced::Padding::ZERO.top(4))
            .into(),
        )
    }

    /// Up to three of the people there, 16 px across, each over the last.
    fn faces(&self, ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
        let mut faces = row![].align_y(Alignment::Center);
        let shown = self.people.len().min(3);
        for (index, person) in self.people.iter().take(3).enumerate() {
            let face = ctx.avatar(person.avatar.as_deref(), &person.name, 16.0, 8.0, 1.0);
            let last = index + 1 == shown;
            faces = faces.push(
                container(crate::widgets::Overhang::new(face, 0.0, 0.0))
                    .width(if last { 16 } else { 13 })
                    .height(16),
            );
        }
        faces.into()
    }
}

/// A card's first line: what it is, a tag beside it, and Discord's more
/// button on anyone else's.
fn card_head<'a>(
    ctx: crate::ctx::Ctx<'a>,
    words: &'a str,
    tag: Option<Element<'a, Message>>,
    more: bool,
    inks: &Inks,
) -> Element<'a, Message> {
    let mut head = row![
        row![
            text(words)
                .size(12)
                .line_height(iced::Pixels(16.0))
                .font(MEDIUM)
                .color(inks.strong)
        ]
        .push(tag)
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill)
    ]
    .spacing(4)
    .height(16)
    .align_y(Alignment::Center);
    if more {
        let face = ctx.look.glyph(Icon::Ellipsis, 16, inks.link);
        head = head.push(ctx.look.face_button(
            face,
            20.0,
            tr("More"),
            Message::Profile(super::Event::ActivityMenu(false)),
        ));
    }
    head.into()
}

/// Where up to four people's faces stand in the voice card's 60 px tile: how
/// far in and down each is and how wide, by how many there are.
const BUBBLES: [&[(f32, f32, f32)]; 4] = [
    &[(15.0, 15.0, 28.0)],
    &[(7.0, 7.0, 20.0), (25.0, 25.0, 26.0)],
    &[(10.0, 5.0, 18.0), (31.0, 15.0, 22.0), (5.0, 29.0, 24.0)],
    &[
        (5.0, 5.0, 22.0),
        (33.0, 7.0, 18.0),
        (7.0, 33.0, 18.0),
        (31.0, 31.0, 22.0),
    ],
];

/// The voice channel someone is in, as Discord's voice card shows it on
/// their profile: "In voice", the faces of those there on a tile, the channel
/// and its server, and Join Voice. None when they're in no voice channel this
/// account can see. `popout` is the small profile's, with its more button.
pub fn voice_card<'a>(
    ctx: crate::ctx::Ctx<'a>,
    person: &str,
    own: bool,
    inks: &Inks,
    popout: bool,
) -> Option<Element<'a, Message>> {
    let voice = Voice::of(ctx, person)?;
    let theme = ctx.look.theme;
    let (ground, wash, edge) = (theme.raised, theme.grey(0x0a, 0x14), theme.border_subtle());
    let count = voice.people.len().clamp(1, BUBBLES.len());
    let mut tile = iced::widget::stack![
        container(iced::widget::Space::new())
            .width(60)
            .height(60)
            .style(move |_| container::Style {
                background: Some(crate::style::blend(ground, wash).into()),
                border: crate::style::edge(edge, 8),
                ..Default::default()
            })
    ];
    for (person, (x, y, side)) in voice.people.iter().zip(BUBBLES[count - 1]) {
        let ring = theme.ink(0x2c_2d32, 0x1c_1d20);
        let face = ctx.avatar(person.avatar.as_deref(), &person.name, *side, side / 2.0, 1.0);
        let ringed = container(face)
            .padding(2)
            .style(move |_| rounded(ring, (side + 4.0) / 2.0));
        tile = tile.push(container(ringed).padding(iced::Padding {
            top: y + 1.0 - 2.0,
            left: x + 1.0 - 2.0,
            ..iced::Padding::ZERO
        }));
    }
    let open = Message::Side(crate::sidebar::Event::Open(voice.room.to_owned()));
    let words = column![
        row![
            ctx.look.glyph(Icon::Volume, 12, inks.ink),
            button(
                elide(voice.channel.to_owned())
                    .size(14)
                    .line_height(18.0)
                    .font(SEMIBOLD)
                    .color(inks.ink)
            )
            .padding(0)
            .on_press(open)
            .style(ink_style(inks.ink, inks.ink)),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
        elide(yapfast_core::i18n::fill(tr("in {}"), &[&voice.server]))
            .size(12)
            .line_height(16.0)
            .color(inks.ink),
    ]
    .width(Length::Fill);
    let card = column![
        card_head(ctx, tr("In voice"), None, popout && !own, inks),
        row![tile, words].spacing(8).align_y(Alignment::Center),
    ]
    .push(voice.join(ctx, own))
    .spacing(8);
    Some(card.into())
}

/// Discord's picture for a stream that has none of its own yet.
fn stream_started() -> Option<iced::advanced::image::Handle> {
    static PICTURE: std::sync::OnceLock<Option<iced::advanced::image::Handle>> =
        std::sync::OnceLock::new();
    PICTURE
        .get_or_init(|| {
            let whole = image::load_from_memory_with_format(
                include_bytes!("../../../../assets/images/stream-started.webp"),
                image::ImageFormat::WebP,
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

/// The screen someone is sharing, as Discord's card has it on the small
/// profile: "Streaming" and LIVE, its picture, which a click watches, the
/// channel it's in, and Join Voice. None when they share none.
pub fn stream_card<'a>(
    ctx: crate::ctx::Ctx<'a>,
    person: &str,
    own: bool,
    inks: &Inks,
) -> Option<Element<'a, Message>> {
    let voice = Voice::of(ctx, person).filter(|voice| voice.streaming)?;
    let theme = ctx.look.theme;
    let live = crate::controls::live_pill(theme, None);
    let picture: Element<'a, Message> = match stream_started() {
        Some(handle) => iced::widget::image(handle)
            .width(Length::Fill)
            .height(104)
            .into(),
        None => iced::widget::Space::new().height(104).into(),
    };
    let watch = (voice.may_join && !own).then(|| {
        Message::Call(crate::call::Event::ShowPerson(
            voice.room.to_owned(),
            person.to_owned(),
        ))
    });
    let preview = button(
        column![
            picture,
            text(if voice.may_join {
                tr("Stream just started. Get in here!")
            } else {
                tr("No permission")
            })
            .size(14)
            .line_height(iced::Pixels(18.0))
            .font(MEDIUM)
            .color(inks.ink)
            .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .height(142),
    )
    .padding(0)
    .on_press_maybe(watch)
    .style(|_, _| button::Style::default());
    let line = inks.edge;
    let icon: Element<'a, Message> = match voice
        .icon
        .and_then(|url| ctx.picture(url, 16, 16, true))
    {
        Some(handle) => crate::widgets::Pic::square(handle, 16.0).radius(4.0).into(),
        None => iced::widget::Space::new().width(16).height(16).into(),
    };
    let open = Message::Side(crate::sidebar::Event::Open(voice.room.to_owned()));
    let place = row![
        icon,
        ctx.look.glyph(Icon::ChevronRight, 12, inks.ink2),
        row![
            ctx.look.glyph(Icon::Volume, 12, inks.ink2),
            button(
                elide(voice.channel.to_owned())
                    .size(12)
                    .line_height(16.0)
                    .color(inks.ink2)
            )
            .padding(0)
            .on_press(open)
            .style(ink_style(inks.ink2, inks.ink)),
        ]
        .spacing(2)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        voice.faces(ctx),
    ]
    .spacing(4)
    .height(16)
    .align_y(Alignment::Center);
    let card = column![
        card_head(ctx, tr("Streaming"), Some(live), !own, inks),
        preview,
        crate::controls::bar(line, Length::Fill, 1),
        place,
    ]
    .push(voice.join(ctx, own))
    .spacing(8);
    Some(card.into())
}
