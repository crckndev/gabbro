//! A link's or a bot's embed, as Discord's client draws one: its colour
//! bar, author, title, text, fields, pictures and footer.

use iced::{
    Alignment, Color, Element, Length, Padding, Size,
    widget::{container, row, text},
};
use yapfast_core::chat::{self, ChatMessage, Placement};

use crate::{
    app::Message,
    fonts::{MEDIUM, REGULAR, SEMIBOLD},
    markdown::{Dress, Look},
    media::{self, Fit, Gallery, Shot},
    pictures::Icon,
    style::{hex, rounded},
    timeline::EmbedText,
};

use super::{EMBED_BAR, EMBED_WIDTH, PICTURE_RADIUS, THUMBNAIL};
use yapfast_core::i18n::{self, tr};

/// A card whose embeds this account may remove, with Discord's `×` past its
/// top right corner while the pointer is on the card, `width` the room it
/// has. Discord's client hangs
/// the button 20 px outside the card, in the message's right padding, and
/// shows it on the card's hover only; here it takes 20 px beside the card,
/// which narrows only a card that would fill the message's width. Discord's
/// pictures and GIFs shown on their own, without a card, have no button.
pub(super) fn with_suppress<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    card: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let button: Element<'a, Message> = ctx
        .look
        .icon_button(
            Icon::X,
            "",
            Message::Timeline(crate::timeline::Event::SuppressEmbeds(ctx.row_item(index))),
        )
        .size(SUPPRESS_BUTTON, 16)
        .ink(theme.secondary)
        .into();
    // Reserve the button's room without forcing the card to shrink. A
    // shrinking row sizes the card from its title before laying out the
    // description, which fills only the width the title took.
    let base = container(card)
        .max_width(width)
        .padding(Padding::ZERO.right(SUPPRESS_BUTTON));
    // 2 px over the card's top, as Discord's `top: -2px`; the card starts
    // 4 px down.
    let over = container(button)
        .padding(Padding::ZERO.top(2))
        .width(Length::Fill)
        .align_x(Alignment::End);
    crate::widgets::Hover::new(base, over).into()
}

/// The suppress button's side: Discord's 16 px icon with 2 px round it.
const SUPPRESS_BUTTON: f32 = 20.0;

/// What a message whose only content is a card says while link previews are
/// off.
pub(super) fn hidden_card(message: &ChatMessage) -> Option<String> {
    let embed = message.embeds.first()?;
    let pictures = message.attachments.iter().any(|attachment| {
        matches!(
            attachment.placement,
            Placement::Message | Placement::Sticker
        )
    });
    if !message.body.trim().is_empty() || pictures {
        return None;
    }
    Some(if embed.title.is_empty() {
        tr("A card, hidden while link previews are off.").to_owned()
    } else {
        i18n::fill(
            tr("A card, \"{}\", hidden while link previews are off."),
            &[&embed.title],
        )
    })
}

/// How wide a card's inside may be: what's in the most that Discord's
/// client gives one with no large picture, 516 px, less its padding.
const WORDS_ROOM: f32 = 516.0 - EMBED_PADDING_X;
/// The padding at a card's start and end, and what its bar and its line take.
const EMBED_PADDING_X: f32 = 12.0 + 16.0;
const EMBED_EDGE: f32 = EMBED_BAR + 1.0;

/// A link preview or bot card: behind a bar of its colour, its site,
/// author, title (a link to its page), description and fields (inline ones
/// sharing a row) with its small picture beside them, then its large picture
/// and its footer. One with a large picture is as wide as that, and one
/// without as wide as its words.
pub(crate) fn embed<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
    place: usize,
    laid: &'a EmbedText,
    next_part: &mut crate::piece::PartNo,
    width: f32,
) -> Element<'a, Message> {
    let embed = &message.embeds[place];
    let room = (width - EMBED_PADDING_X - EMBED_EDGE).max(1.0);
    let whole = Gallery::of(&message.attachments, Placement::Embed(place), 0.0);
    // Discord gives a card its picture's width and 32 px, of which the bar,
    // the line and the padding take 33: the picture shows a pixel smaller.
    let (cap, fills) = match whole.cells.as_slice() {
        [] => (WORDS_ROOM, false),
        [_] if embed.video || whole.size.width >= 300.0 => (whole.size.width - 1.0, true),
        [_] => (WORDS_ROOM, false),
        _ => (520.0 - EMBED_PADDING_X - EMBED_EDGE, true),
    };
    let cap = cap.min(room);
    let mut below = Vec::new();
    if !whole.is_empty() {
        let gallery = Gallery::of(&message.attachments, Placement::Embed(place), cap);
        below.push((
            16.0,
            crate::message::attachments::embed_gallery(ctx, index, message, &gallery, embed),
        ));
    }
    let thumbnail = message
        .attachments
        .iter()
        .position(|attachment| attachment.placement == Placement::Thumbnail(place))
        .map(|at| {
            let attachment = &message.attachments[at];
            let size = media::coming_size(attachment);
            let scale = (THUMBNAIL / size.width.max(size.height)).min(1.0);
            let size = Size::new((size.width * scale).round(), (size.height * scale).round());
            let shot = ctx.shot(
                Shot::new(attachment.preview.as_ref(), size)
                    .fit(Fit::Contain)
                    .radius(4.0)
                    .covered(crate::message::attachments::covered(ctx, message, at))
                    .worded(crate::message::attachments::cover_words(ctx, message)),
            );
            crate::message::attachments::pressed(ctx, index, message, at, shot)
        });
    let words = words(ctx, embed, laid, index, next_part, true);
    below.extend(foot(ctx, embed));
    framed(
        ctx,
        crate::widgets::card::card(words, thumbnail, below, cap, fills).into(),
        embed.color,
        2.0,
    )
}

/// A found message's embed: its card's text alone, with no pictures and no
/// link of its own, since a click on it goes to the message. Its parts are
/// not selected: a found card has no timeline row. `None` for an embed with
/// no text, which would be an empty bar.
pub(crate) fn compact<'a>(
    ctx: crate::ctx::Ctx<'a>,
    embed: &'a chat::Embed,
    laid: &'a EmbedText,
) -> Option<Element<'a, Message>> {
    let mut next_part = crate::markdown::FIRST_PART;
    let words = words(ctx, embed, laid, usize::MAX, &mut next_part, false);
    let below: Vec<_> = foot(ctx, embed).into_iter().collect();
    if words.is_empty() && below.is_empty() {
        return None;
    }
    Some(framed(
        ctx,
        crate::widgets::card::card(words, None, below, WORDS_ROOM, false).into(),
        embed.color,
        2.0,
    ))
}

/// An embed's words, each with the room over it: its site, author, title,
/// description and fields. `links` makes its author and title open their
/// pages; a found card's are plain text. The text is laid out in `row` from
/// `next_part`.
fn words<'a>(
    ctx: crate::ctx::Ctx<'a>,
    embed: &'a chat::Embed,
    laid: &'a EmbedText,
    row: usize,
    next_part: &mut crate::piece::PartNo,
    links: bool,
) -> Vec<(f32, Element<'a, Message>)> {
    let theme = ctx.look.theme;
    let strong = theme.strong();
    let mut words = Vec::new();
    let look = |size: f32, line_height: f32, ink: Color| Look {
        size,
        line_height,
        ink,
    };
    let dress = Dress {
        hugs: true,
        emoji: Some(EMOJI),
        ..Dress::default()
    };
    let heavy = Dress {
        font: Some(SEMIBOLD),
        ..dress
    };
    // A found card's links aren't: its rows answer no press.
    let part = if links { row } else { usize::MAX };
    if !embed.provider.is_empty() {
        words.push((
            GAP,
            ctx.cover_plain(
                &embed.provider,
                text(embed.provider.as_str())
                    .size(theme.type_size("small", 12.0))
                    .line_height(iced::Pixels(16.0))
                    .font(theme.font("small", REGULAR))
                    .color(theme.secondary),
            ),
        ));
    }
    if !embed.author.is_empty() {
        let name = ctx.cover_plain(
            &embed.author,
            ctx.body_dressed(
                &laid.author,
                part,
                crate::piece::PartNo::MAX,
                look(theme.type_size("names", 14.0), 22.0, strong),
                Dress {
                    quiet_links: true,
                    ..heavy
                },
            ),
        );
        words.push((GAP, with_icon(ctx, embed.author_icon.as_deref(), 24, name)));
    }
    if !embed.title.is_empty() {
        words.push((
            GAP,
            ctx.cover_plain(
                &embed.title,
                ctx.body_dressed(
                    &laid.title,
                    part,
                    crate::piece::PartNo::MAX,
                    look(theme.type_size("headings", 16.0), 22.0, strong),
                    Dress {
                        quiet_links: !links,
                        low_emoji: true,
                        ..heavy
                    },
                ),
            ),
        ));
    }
    // Discord's mentions in an embed arrive as names, without the
    // mention spans that would let body_view cover them individually.
    let mut body = |said: &str, body: &'a crate::markdown::Body, ink: Color, dress: Dress| {
        let first = EmbedText::number_body(next_part, body);
        ctx.cover_plain(
            said,
            ctx.body_dressed(body, row, first, look(14.0, 18.0, ink), dress),
        )
    };
    if !laid.description.parts.is_empty() {
        words.push((
            GAP,
            body(&embed.description, &laid.description, theme.text, dress),
        ));
    }
    if !laid.fields.is_empty() {
        let fields: Vec<(Element<'a, Message>, bool)> = laid
            .fields
            .iter()
            .zip(&embed.fields)
            .map(|((name, value), field)| {
                let cell = crate::widgets::card::stack(vec![
                    (0.0, body(&field.name, name, strong, heavy)),
                    (2.0, body(&field.value, value, theme.text, dress)),
                ]);
                (cell.into(), field.inline)
            })
            .collect();
        words.push((GAP, crate::widgets::card::fields(fields).into()));
    }
    words
}

/// The room over each part of a card but its large picture, and the side of
/// an emoji in its text.
const GAP: f32 = 8.0;
const EMOJI: f32 = 18.0;

/// An embed's last line: its footer and when it's from.
fn foot<'a>(
    ctx: crate::ctx::Ctx<'a>,
    embed: &'a chat::Embed,
) -> Option<(f32, Element<'a, Message>)> {
    let when = embed.timestamp.map(|at| {
        yapfast_core::clock::calendar(
            at,
            yapfast_core::clock::now_ms() / 1000,
            ctx.layout.prefs.twelve_hour(),
        )
    });
    if embed.footer.is_empty() && when.is_none() {
        return None;
    }
    let theme = ctx.look.theme;
    let mut said: Vec<iced::widget::text::Span<'a, String>> = Vec::with_capacity(5);
    if !embed.footer.is_empty() {
        said.push(iced::widget::span(embed.footer.as_str()));
    }
    if let Some(when) = when {
        if !said.is_empty() {
            // The dot has 4 px at each side: an em of space that wide.
            let room = || iced::widget::span("\u{2003}").size(4.0);
            said.extend([room(), iced::widget::span("•"), room()]);
        }
        said.push(iced::widget::span(when));
    }
    let line = iced::widget::rich_text(said)
        .size(theme.type_size("small", 12.0))
        .line_height(iced::Pixels(16.0))
        .font(theme.font("small", MEDIUM))
        .color(theme.text);
    let line = ctx.cover_plain(&embed.footer, line);
    Some((GAP, with_icon(ctx, embed.footer_icon.as_deref(), 20, line)))
}

/// `words` after the round picture at `icon`, `side` across, when there's one.
fn with_icon<'a>(
    ctx: crate::ctx::Ctx<'a>,
    icon: Option<&'a str>,
    side: u32,
    words: Element<'a, Message>,
) -> Element<'a, Message> {
    let Some(url) = icon else {
        return words;
    };
    let across = side as f32;
    let pixels = ctx.pixels(side);
    let picture: Element<'a, Message> = match ctx.picture(url, pixels, pixels, false) {
        Some(picture) => iced::widget::image(picture)
            .width(across)
            .height(across)
            .border_radius(across / 2.0)
            .into(),
        None => iced::widget::Space::new()
            .width(across)
            .height(across)
            .into(),
    };
    row![picture, words]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

/// An embed's card round `content`: the bar at its left in `colour` (the
/// card's own grey without one, the accent in a theme that styles embeds),
/// its ground, the 1 px line a dark card has, its padding (10 above, 16
/// below and at its end, 12 after the bar), a theme's embed art and
/// outline, at most `EMBED_WIDTH` wide: a plugin's card under a message.
pub(crate) fn card_frame<'a>(
    ctx: crate::ctx::Ctx<'a>,
    beside: Element<'a, Message>,
    colour: Option<u32>,
) -> Element<'a, Message> {
    container(framed(ctx, beside, colour, 10.0))
        .max_width(EMBED_WIDTH)
        .into()
}

/// [`card_frame`] as wide as what's in it, `top` of padding over that.
fn framed<'a>(
    ctx: crate::ctx::Ctx<'a>,
    beside: Element<'a, Message>,
    colour: Option<u32>,
    top: f32,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    // Discord takes white for no colour at all.
    let colour = colour.filter(|colour| *colour != 0xff_ffff);
    let theme_embeds = ctx
        .themes
        .content(&theme.id, ctx.layout.theme_content.contains(&theme.id))
        .is_some_and(|c| c.embeds == yapfast_core::themes::content::Follow::Theme);
    // Discord's dark card has a 1px line round it, in a step above its
    // ground, that its bar covers on the left.
    let (stock_bar, stock_ground, line) = if theme.bonfire {
        (
            colour.map_or(theme.ink(0x3a3a40, 0x2c2c2f), hex),
            theme.ink(0x242429, 0x0a0a0c),
            Some(theme.ink(0x313137, 0x26262a)),
        )
    } else {
        (colour.map_or(theme.edge, hex), theme.sidebar, None)
    };
    let bar_ink = if theme_embeds {
        theme.accent
    } else {
        stock_bar
    };
    let surface = yapfast_core::themes::package::art::ArtSurface::Embed;
    let decorated =
        ctx.themes.decorates(&theme.id, surface) || theme.package_paint("embed").is_some();
    let ground = if decorated {
        Color::TRANSPARENT
    } else {
        stock_ground
    };
    let line = line.filter(|_| !decorated);
    let mut border = theme.surface_border("embed", 4.0, 0.0, Color::TRANSPARENT);
    let outline_fallback = border;
    if theme.outline("embed").is_some() {
        border.width = 0.0;
    } else if let Some(line) = line
        && border.width == 0.0
    {
        (border.width, border.color) = (1.0, line);
    }
    let shadow = theme.surface_shadow("embed", iced::Shadow::default());
    let inset = if line.is_some() { 1.0 } else { 0.0 };
    let body = container(beside)
        .padding(Padding {
            top: top + inset,
            bottom: 16.0 + inset,
            left: EMBED_BAR + 12.0,
            right: 16.0 + inset,
        })
        .style(move |_| iced::widget::container::Style {
            background: Some(ground.into()),
            border,
            shadow,
            ..Default::default()
        });
    // The bar covers the line at the card's start, in its corners.
    let bar = container(iced::widget::Space::new())
        .width(EMBED_BAR)
        .height(Length::Fill)
        .style(move |_| {
            rounded(
                bar_ink,
                iced::border::Radius {
                    top_left: border.radius.top_left,
                    bottom_left: border.radius.bottom_left,
                    ..iced::border::Radius::default()
                },
            )
        });
    let shown = iced::widget::stack![body, bar];
    let shown = crate::theme_art::surface(shown, ctx, surface);
    crate::theme_art::outlined(
        shown,
        ctx,
        yapfast_core::themes::layout::BorderPlace::Embed,
        "embed",
        4.0,
        outline_fallback.width,
        outline_fallback.color,
    )
}
