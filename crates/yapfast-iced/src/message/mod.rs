//! One message's content in the timeline: the gutter (the author's avatar,
//! a notice's icon, the time beside a grouped message under the pointer, a
//! reply's spine), the line above (the reply it quotes, the command it
//! answers), the author line, the text in its blocks, `(edited)`, picture
//! previews (GIFs playing), reaction chips with who reacted in their
//! tooltips, and the card of the thread a message started.

use iced::{
    Alignment, Element, Length, Padding, Point,
    widget::{Space, button, column, container, mouse_area, progress_bar, row, span, stack, text},
};
use std::{borrow::Cow, sync::Arc};

use yapfast_core::chat::{self, ChatMessage, NoticeKind, Placement};
use yapfast_core::themes::layout::MessageStyle;

use crate::{
    app::{App, Message},
    controls::{self, placed},
    fonts::{ITALIC, MEDIUM, REGULAR, SEMIBOLD, shown_name, style_font},
    looks::{self, Chip},
    markdown::{FIRST_PART, Look},
    media::Gallery,
    pictures::{Face, Icon},
    piece::Piece,
    style::{CHIP, hex},
    timeline::{AUTHOR_GAP, CONTENT_PAD, END_PAD, RowLook},
    widgets::{Fold, RightPress},
};
use yapfast_core::i18n::{self, tr};

pub mod attachments;
mod beside;
mod compact;
pub(crate) mod embed;
pub mod hover_bar;

#[cfg(feature = "plugins")]
pub(crate) use embed::card_frame;
mod invite;
mod reaction_chips;

pub use attachments::files;
#[cfg(test)]
pub use reaction_chips::CHIP_HEIGHT;
pub use reaction_chips::reacts;

/// The line above a reply or a command's answer, and its avatar.
/// A reply's quote and a used command's line: how tall, and the room under
/// them.
const HEADER_LINE: f32 = 18.0;
const HEADER_GAP: f32 = 4.0;
const HEADER_AVATAR: f32 = 16.0;
/// A custom emoji's picture on a reply's quote line.
const REPLY_EMOJI: u32 = 16;
/// An embed at its widest, its bar and its thumbnail at its widest.
const EMBED_WIDTH: f32 = 432.0;
const EMBED_BAR: f32 = 4.0;
const THUMBNAIL: f32 = 80.0;
/// Embed descriptions and fields share consecutive parts after the
/// message body and before a bot's cards (`components.rs`).
pub const EMBED_PARTS: crate::piece::PartNo = 16384;
/// A thread's card under its message at its widest.
const THREAD_WIDTH: f32 = 480.0;
/// A file's card at its widest, and its icon.
pub(crate) const FILE_CARD_WIDTH: f32 = 432.0;
const FILE_ICON: u32 = 30;
/// An embed's padding across, around its text and pictures.
const EMBED_PADDING: f32 = 4.0 + 12.0 + 16.0;
/// A custom emoji's picture on a reaction's chip.
const REACTION_EMOJI: u32 = 20;
/// A picture's corners in a message.
pub const PICTURE_RADIUS: f32 = 8.0;
/// A message's sticker, as Discord draws it whatever size its picture is.
pub const STICKER: f32 = 160.0;
/// The play mark over a video's poster.
const PLAY_BADGE: f32 = 48.0;
/// The reply spine's square.
const SPINE: u32 = 33;
/// The hover bar's buttons.
const BAR_BUTTON: f32 = 28.0;
/// A message's hover bar's height: its buttons and its 3 px padding.
pub const BAR_HEIGHT: f32 = BAR_BUTTON + 6.0;
/// The room an author line keeps for its time and badges after the name.
const NAME_TIME_ROOM: f32 = 64.0;
/// Discord's flag on an answer only this account sees.
pub const EPHEMERAL: u64 = 1 << 6;
/// Discord's flag on an app's answer still to come.
pub const LOADING: u64 = 1 << 7;
/// How long Discord's client waits for an answer still to come before it
/// says the app didn't respond: 15 minutes from the message's time.
const THINKING_SECS: u64 = 15 * 60;

/// A message's avatar or author was clicked: the card opens 8 px beside
/// what was, its top level with it.
pub fn open_author(app: &mut App, index: usize) -> iced::Task<Message> {
    let Some(message) = crate::timeline::row_message(app, index) else {
        return iced::Task::none();
    };
    let spot = app.pressed_spot(app.link_spot.get());
    let width = crate::profile::WIDTH;
    let beside = if spot.x + spot.width + 8.0 + width <= app.window.width - 8.0 {
        spot.x + spot.width + 8.0
    } else {
        (spot.x - width - 8.0).max(8.0)
    };
    // A Discord author's sender is `discord:` and their id; the
    // profile is asked for by the id, as the member list's is.
    let sender = &message.sender;
    let user = yapfast_core::discord::sender_user(sender).unwrap_or(sender);
    app.open_card(user.to_owned(), Point::new(beside, spot.y))
}

/// What `revealed` holds for a blocked person's message shown.
pub fn blocked_key(item: &str) -> String {
    format!("{item}/blocked")
}

/// Whether a key `revealed` holds is a spoiler uncovered: one in a message's
/// text (`item/index`, as `yapfast_core::spoiler::link` names it) or over
/// its attachment ([`reveal_key`]).
pub fn is_spoiler_key(key: &str) -> bool {
    key.rsplit_once('/').is_some_and(|(_, index)| {
        let index = index.strip_prefix(['a', 'c']).unwrap_or(index);
        !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// A component preview uncovered by clicking its spoiler.
pub fn card_key(item: &str, place: usize) -> String {
    format!("{item}/c{place}")
}

/// What `revealed` holds for a long message shown whole.
pub fn fold_key(item: &str) -> String {
    format!("{item}/more")
}

/// What `revealed` holds for a message's attachment shown past its
/// spoiler's cover.
pub fn reveal_key(item: &str, index: usize) -> String {
    format!("{item}/a{index}")
}

/// Row `index`'s message, beside its gutter.
pub fn message_content<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    look: &'a RowLook,
) -> Element<'a, Message> {
    let Some(message) = ctx.row_message(index) else {
        return Space::new().into();
    };
    if (message.blocked || message.ignored)
        && !ctx
            .lanes
            .timeline
            .revealed
            .contains(&blocked_key(&message.item))
    {
        return hidden_row(ctx, look, message.blocked);
    }
    let theme = ctx.look.theme;
    let package_layout = ctx.themes.package_layout(&theme.id);
    let message_style = package_layout
        .and_then(|layout| layout.messages)
        .unwrap_or(MessageStyle::Flat);
    let header = message.reply.is_some() || message.used.is_some();
    // Discord's Compact display: every message on its own line, the time,
    // avatar and name before its text (see `compact::Line`).
    let compact = message.notice.is_none() && message_style == MessageStyle::Flat && compact(ctx);
    // A bubble hugs its words, as the Slint build's bubbles do, up to the
    // theme's share of the lane; anything that fills (a code block, an
    // embed) still takes that share.
    let hugs = message_style == MessageStyle::Bubbles
        && message.notice.is_none()
        && !editing_row(ctx, message);
    let mut content = column![].width(if hugs { Length::Shrink } else { Length::Fill });
    let above = if let Some(reply) = &message.reply {
        Some(reply_line(ctx, index, look, reply))
    } else {
        message
            .used
            .as_ref()
            .map(|used| used_line(ctx, index, used))
    };
    let above = match above {
        Some(line) if !compact => {
            content = content.push(container(line).padding(Padding::ZERO.bottom(HEADER_GAP)));
            None
        }
        above => above,
    };
    if look.first
        && !compact
        && message.notice.is_none()
        && message_style != MessageStyle::Irc
        && !(message_style == MessageStyle::Bubbles && message.own)
    {
        content = content.push(
            container(timed_out_mark(
                ctx,
                message,
                author_line(ctx, index, message),
            ))
            .padding(Padding::ZERO.bottom(AUTHOR_GAP)),
        );
    }
    if message.forwarded {
        content = content.push(
            row![
                ctx.look.glyph(Icon::Forward, 16, theme.muted),
                text(tr("Forwarded"))
                    .size(theme.type_size("body", 14.0))
                    .font(theme.font("body", ITALIC))
                    .color(theme.muted)
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    // A deleted message the log kept is in red words, or on a red ground; a
    // deleted row a plugin kept is drawn as that plugin chose: red, faded,
    // both or neither.
    let logged = message.deleted_at.is_some();
    #[cfg(feature = "plugins")]
    let retained = (message.deleted && !logged).then_some(ctx.state.retained_look);
    #[cfg(not(feature = "plugins"))]
    let retained: Option<()> = None;
    let ink = if let Some(_look) = retained {
        #[cfg(feature = "plugins")]
        {
            let ink = if _look.red_text {
                theme.danger
            } else {
                theme.text
            };
            if _look.faded {
                iced::Color {
                    a: ink.a * 0.55,
                    ..ink
                }
            } else {
                ink
            }
        }
        #[cfg(not(feature = "plugins"))]
        theme.muted
    } else if logged {
        if ctx.layout.extras.log_ground {
            theme.text
        } else {
            LOGGED
        }
    } else if message.deleted || message.delivery != chat::Delivery::default() {
        theme.muted
    } else if let Some(notice) = &message.notice {
        match notice.kind {
            NoticeKind::Stage(_) => theme.channel_white,
            NoticeKind::Security { .. } => theme.text,
            _ => theme.channel_read,
        }
    } else if message_style == MessageStyle::Bubbles && message.own {
        package_layout
            .and_then(|layout| layout.bubbles.own_text)
            .map(crate::themes::argb)
            .unwrap_or(theme.on_accent)
    } else {
        theme.text
    };
    let editing = ctx.composer.editing.as_deref() == Some(message.item.as_str());
    // In Compact the text's first line runs on after the name when it's a
    // line of words: a block (code, a quote) starts under it, as in
    // Discord's client.
    let lead = (compact
        && !editing
        && !message.forwarded
        && look.body.parts.first().is_some_and(|part| {
            part.shape == crate::markdown::Shape::Text && !part.quoted && part.margin == 0.0
        })
        && !look.body.is_empty())
    .then(yapfast_iced_kit::piece::Lead::default);
    let body_look = Look {
        size: text_size(ctx),
        line_height: line_height(ctx),
        ink,
    };
    // What it said before each edit the log saw, over what it says now, a
    // little dimmer.
    for said in &look.body.past {
        let dim = Look {
            ink: crate::theme::mix(ink, iced::Color::BLACK, 0.8),
            ..body_look
        };
        // Outside the selection, which counts the message's own words.
        content = content.push(ctx.cover_message(ctx.body_view(said, usize::MAX, 0, dim)));
    }
    let mut first = None;
    if editing {
        content = content.push(crate::edit::inline_edit(ctx));
    } else if let Some(lead) = &lead {
        // Compact: the first part beside the name, the rest under it.
        let mut parts = ctx
            .body_parts(
                &look.body,
                index,
                FIRST_PART,
                body_look,
                Some(lead.clone()),
                crate::markdown::Dress::default(),
            )
            .into_iter();
        let fold = |body| {
            if ctx.layout.collapse_long {
                folding(ctx, index, body)
            } else {
                body
            }
        };
        first = parts
            .next()
            .map(|part| (ctx.cover_message(fold(part)), lead.clone()));
        let rest: Vec<_> = parts.collect();
        if !rest.is_empty() {
            content =
                content.push(ctx.cover_message(fold(column(rest).width(Length::Fill).into())));
        }
    } else if !look.body.is_empty() {
        // A kept deleted row the plugin asked struck through is, every word.
        #[cfg(feature = "plugins")]
        let strike = retained.is_some_and(|look| look.strike);
        #[cfg(not(feature = "plugins"))]
        let strike = false;
        let body = crate::markdown::struck(strike, || {
            ctx.body_view(&look.body, index, FIRST_PART, body_look)
        });
        let body = if ctx.layout.collapse_long {
            folding(ctx, index, body)
        } else {
            body
        };
        // Streamer mode's Messages switch covers what's said.
        let said = ctx.cover_message(body);
        content = match &message.notice {
            None => content.push(said),
            Some(notice) => content.push(notice_line(ctx, index, message, notice, said)),
        };
    }
    // A message a plugin sent says which, whatever the plugin draws.
    #[cfg(feature = "plugins")]
    if let Some(name) = ctx.state.plugin_sent_by.get(&message.item) {
        content = content.push(crate::plugin_slots::sent_by(theme, name));
    }
    // What plugins add under the text: a line, a card, and the word that
    // they styled it, each under its plugin's name (`plugin_slots.rs`).
    #[cfg(feature = "plugins")]
    if !editing
        && let Some(slots) = ctx.state.plugin_slots.as_deref()
        && let Some(under) = crate::plugin_slots::under_message(ctx, slots, &message.item)
    {
        content = content.push(under);
    }
    if message.flags & LOADING != 0 {
        content = content.push(thinking(ctx, message));
    }
    let link_previews = ctx.layout.prefs.link_previews.unwrap_or(true);
    // What comes with the words, one under another 4 px apart, 2 px under
    // them and over the message's end, as in Discord's client.
    let mut tail: Vec<Element<'a, Message>> = Vec::new();
    // Invite cards come before the files and the link previews, as in
    // Discord's client.
    if link_previews {
        for code in &look.body.invites {
            if let Some(card) = invite::card(ctx, message.own, code) {
                tail.push(ctx.cover_message(card));
            }
        }
    }
    // A plugin that hides the row's media (`hide_media`) takes its pictures,
    // stickers and files out of it.
    let media = !look.body.media_hidden;
    // Pictures a plugin hid or made stickers of (`hide_links`,
    // `sticker_links`) are placed as it said.
    let attachments = look.body.attachments(message);
    let gallery = Gallery::of(
        attachments,
        Placement::Message,
        content_width_of(ctx, index),
    );
    if media && !gallery.is_empty() {
        tail.push(ctx.private_shape(
            crate::privacy::Detail::Messages,
            crate::message::attachments::gallery(ctx, index, message, &gallery),
            PICTURE_RADIUS,
        ));
    }
    if media
        && let Some(stickers) = crate::message::attachments::stickers(ctx, message, attachments)
    {
        tail.push(ctx.private_shape(
            crate::privacy::Detail::Messages,
            stickers,
            PICTURE_RADIUS,
        ));
    }
    for (at, (index, attachment)) in files(message, Placement::Message)
        .enumerate()
        .filter(|_| media)
    {
        // A voice message's recording is its first attachment.
        if at == 0
            && let Some(voice) = &message.voice
        {
            tail.push(ctx.cover_message(crate::playback::voice_card(ctx, message, voice)));
            continue;
        }
        if attachment.audio {
            tail.push(
                ctx.cover_message(crate::playback::audio_card(ctx, message, index, attachment)),
            );
            continue;
        }
        tail.push(ctx.cover_message(crate::message::attachments::file_card(
            ctx,
            &message.item,
            index,
            attachment,
        )));
    }
    if let Some(poll) = &message.poll {
        tail.push(crate::polls::view(ctx, message, poll));
    }
    if link_previews {
        let mut next_part = EMBED_PARTS;
        for place in 0..message.embeds.len() {
            if let Some(laid) = look.body.embeds.get(place) {
                let width = content_width_of(ctx, index);
                let card = crate::message::embed::embed(
                    ctx,
                    index,
                    message,
                    place,
                    laid,
                    &mut next_part,
                    width,
                );
                tail.push(ctx.cover_message(if message.can_suppress_embeds {
                    embed::with_suppress(ctx, index, card, width)
                } else {
                    card
                }));
            }
        }
    } else if let Some(hidden) = embed::hidden_card(message) {
        // A bot's card can be the whole message: say it's there.
        tail.push(
            ctx.cover_message(
                text(hidden)
                    .size(text_size(ctx))
                    .color(ctx.look.theme.muted),
            ),
        );
    }
    for (place, card) in message.cards.iter().enumerate() {
        if card.from_embed && !link_previews {
            continue;
        }
        if let Some(bodies) = look.body.cards.get(place) {
            let rendered = if card.spoiler
                && !ctx
                    .lanes
                    .timeline
                    .revealed
                    .contains(&card_key(&message.item, place))
            {
                mouse_area(
                    container(ctx.spoiler_cover(PICTURE_RADIUS, None))
                        .width(Length::Fill)
                        .max_width(EMBED_WIDTH)
                        .height(60),
                )
                .on_press(Message::Timeline(crate::timeline::Event::RevealCard(
                    ctx.row_item(index),
                    place,
                )))
                .interaction(iced::mouse::Interaction::Pointer)
                .into()
            } else {
                crate::components::app_card(ctx, index, message, card, bodies)
            };
            tail.push(ctx.cover_message(
                if card.from_embed && message.can_suppress_embeds {
                    let width = content_width_of(ctx, index);
                    embed::with_suppress(ctx, index, rendered, width)
                } else {
                    rendered
                },
            ));
        }
    }
    if let Some(failed) = crate::components::bot_failed(ctx, message) {
        tail.push(failed);
    }
    if let Some(origin) = &message.forward_origin
        && let Some(footer) = forward_footer(ctx, look, origin)
    {
        tail.push(footer);
    }
    // In bubbles the reactions sit under the bubble, on its side, as
    // Slint's; elsewhere they end the message.
    let bubbled = message_style == MessageStyle::Bubbles && message.notice.is_none();
    let mut under = None;
    if !message.reactions.is_empty() {
        let chips = container(crate::message::reaction_chips::reactions(
            ctx, index, message,
        ))
        .padding(Padding::ZERO.top(2).bottom(if theme.packaged() { 0 } else { 2 }));
        if bubbled {
            under = Some(chips);
        } else {
            tail.push(chips.into());
        }
    }
    if !tail.is_empty() {
        content = content.push(column(tail).spacing(4).padding([2, 0]));
    }
    if let Some(delivery) = delivery_line(ctx, message) {
        content = content.push(delivery);
    }
    if message.flags & EPHEMERAL != 0 {
        content = content.push(ephemeral_line(ctx, message));
    }
    // Last, under the reactions, as in Discord's client.
    if let Some(thread) = &message.thread {
        content = content.push(thread_card(
            ctx,
            ctx.row_item(index),
            thread,
            message.notice.is_some(),
        ));
    }
    let avatars = package_layout.and_then(|layout| layout.chat_avatars) != Some(false);
    let show_gutter = message.notice.is_some()
        || (avatars
            && !compact
            && message_style != MessageStyle::Irc
            && !(message_style == MessageStyle::Bubbles && message.own));
    let above_it = if header {
        message.reply.as_ref().map_or(HEADER_LINE, quote_height) + HEADER_GAP
    } else {
        0.0
    };
    let gutter = show_gutter.then(|| gutter(ctx, index, message, look, above_it));
    let avatar = crate::timeline::avatar(theme);
    let gutter_width = if show_gutter {
        crate::timeline::gutter(theme)
    } else {
        0.0
    };
    let lane: Element<'a, Message> = match message_style {
        MessageStyle::Irc if message.notice.is_none() => {
            let time_width = package_layout
                .and_then(|layout| layout.irc.time_width)
                .unwrap_or(64.0);
            let nick_width = package_layout
                .and_then(|layout| layout.irc.nick_width)
                .unwrap_or(112.0);
            let separator = package_layout
                .and_then(|layout| layout.irc.separator.clone())
                .unwrap_or_default();
            let rule = package_layout.and_then(|layout| layout.irc.rule) == Some(true);
            let mut line = row![].spacing(6).align_y(Alignment::Start);
            if time_width > 0.0 {
                line = line.push(
                    container(
                        text(ctx.themes.marked_time(&theme.id, &look.time))
                            .size(theme.type_size("time", 12.0))
                            .font(theme.font("time", MEDIUM))
                            .color(theme.muted),
                    )
                    .width(time_width)
                    .align_x(Alignment::End),
                );
            }
            // As Slint's irc log: the nick on a group's first line only,
            // its column blank under it.
            let nick: Element<'a, Message> = if look.first {
                // The person's own name style, as the other layouts keep it
                // unless the theme may restyle names.
                let style = looks::name_look(
                    ctx.state.cosmetics.style(message.style.as_deref()),
                    &message.author,
                    ctx.in_server,
                    theme.dark,
                );
                ctx.person_name(
                    ctx.themes.marked(
                        &theme.id,
                        yapfast_core::themes::chrome::Place::Author,
                        ctx.layout
                            .display_name(ctx.state, &message.sender, &message.author),
                    ),
                    crate::people::NameInk::new(
                        14.0,
                        500,
                        message.color.map_or(theme.text, crate::style::hex),
                    )
                    .style(style.as_ref())
                    .key(message.sender.as_str()),
                )
            } else {
                Space::new().into()
            };
            line = line.push(
                container(nick)
                    .width(nick_width)
                    .clip(true)
                    .align_x(Alignment::End),
            );
            if rule {
                let separator = package_layout
                    .and_then(|layout| layout.irc.separator.clone())
                    .unwrap_or_else(|| "│".into());
                if !separator.is_empty() {
                    line = line.push(crate::theme_art::irc_rule(
                        separator,
                        text_size(ctx),
                        line_height(ctx),
                        theme.font("body", REGULAR),
                        theme.faint,
                        content.into(),
                    ));
                } else {
                    line = line.push(content);
                }
            } else {
                if !separator.is_empty() {
                    line = line.push(text(separator).size(text_size(ctx)).color(theme.faint));
                }
                line = line.push(content);
            }
            // Slint's log starts the chat's padding in, not a gutter's.
            let lead = theme.spacing().chat_padding.unwrap_or(END_PAD);
            container(line)
                .width(Length::Fill)
                .padding(Padding {
                    top: CONTENT_PAD,
                    bottom: CONTENT_PAD,
                    left: lead,
                    right: if editing { 21.0 } else { END_PAD },
                })
                .into()
        }
        MessageStyle::Bubbles if message.notice.is_none() => {
            let stock = yapfast_core::themes::layout::Bubbles::default();
            let bubbles = package_layout.map_or(&stock, |layout| &layout.bubbles);
            let (across, down) = bubbles
                .padding
                .unwrap_or(yapfast_core::themes::layout::BUBBLE_PADDING);
            let background = if message.own {
                bubbles
                    .own
                    .as_ref()
                    .map(crate::themes::paint)
                    .unwrap_or_else(|| theme.accent.into())
            } else {
                bubbles
                    .other
                    .as_ref()
                    .map(crate::themes::paint)
                    .unwrap_or_else(|| theme.raised.into())
            };
            let radius = bubbles
                .radius
                .unwrap_or_else(|| theme.surface_radius("card", 12.0));
            let gel = if message.own {
                &bubbles.own_gel
            } else {
                &bubbles.other_gel
            };
            let padded = container(content).padding([down, across]);
            // A mention's tint lies on the bubble under its words, as
            // Slint's `mark`, and the jump's light: never a band across the
            // row.
            let pointed_mark = hover_bar::lit(ctx, &message.item);
            let jumped = ctx.lanes.timeline.jump_lit.as_deref() == Some(message.item.as_str());
            let mark = if look.highlighted {
                Some(crate::timeline::mentioned(theme, pointed_mark))
            } else if jumped {
                Some(iced::Color {
                    a: 0.14,
                    ..theme.accent
                })
            } else {
                None
            };
            let padded: Element<'a, Message> = match mark {
                Some(mark) => iced::widget::Stack::with_children([padded.into()])
                    .push_under(
                        container(Space::new())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(move |_| container::Style {
                                background: Some(mark.into()),
                                border: iced::Border {
                                    radius: radius.into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                    )
                    .into(),
                None => padded.into(),
            };
            let mut bubble: Element<'a, Message> = if gel.is_empty() {
                let ground = move |_: &_| container::Style {
                    background: Some(background),
                    border: iced::Border {
                        radius: radius.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                // The theme's pictures on the bubble lie over its ground,
                // under its words; the words keep the bubble's size.
                match crate::theme_art::bubble_layers(ctx, message.own, radius) {
                    Some(art) => iced::widget::Stack::with_children([padded])
                        .push_under(art)
                        .push_under(
                            container(Space::new())
                                .width(Length::Fill)
                                .height(Length::Fill)
                                .style(ground),
                        )
                        .into(),
                    None => container(padded).style(ground).into(),
                }
            } else {
                crate::theme_art::gel_bubble(padded, background, radius, gel.clone())
            };
            let pointed_here = hover_bar::lit(ctx, &message.item);
            // Under the pointer the bubble takes Slint's tint: the
            // overlay colour at 8% over it.
            if pointed_here {
                let tint = theme.wash(0.08);
                bubble = iced::widget::Stack::with_children([bubble])
                    .push(
                        container(Space::new())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(move |_| container::Style {
                                background: Some(tint.into()),
                                border: iced::Border {
                                    radius: radius.into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                    )
                    .into();
            }
            if let Some(share) = bubbles.max_width {
                // A share of the lane the bubble is in: the theme's chat
                // width, or the list's own while the window is narrower.
                let lane = package_layout
                    .and_then(|layout| layout.chat_max_width)
                    .unwrap_or(960.0)
                    .min(ctx.lane_place(index).0.width.max(1.0));
                bubble = container(bubble)
                    .max_width((lane * share / 100.0).max(120.0))
                    .into();
            }
            let bubble = crate::theme_art::outlined(
                bubble,
                ctx,
                yapfast_core::themes::layout::BorderPlace::Message,
                "card",
                radius,
                0.0,
                theme.line,
            );
            // As Slint: the hover bar beside the bubble, not at the row's
            // end (the timeline leaves it out for bubbles).
            let bubble = match hover_bar::lit(ctx, &message.item)
                .then(|| hover_bar::hover_bar(ctx, index))
                .flatten()
            {
                Some(bar) => beside::Beside::new(bubble, bar, message.own).into(),
                None => bubble,
            };
            let bubble: Element<'a, Message> = match under {
                Some(chips) => column![bubble, chips]
                    .align_x(if message.own {
                        Alignment::End
                    } else {
                        Alignment::Start
                    })
                    .into(),
                None => bubble,
            };
            let aligned = if message.own {
                row![Space::new().width(Length::Fill), bubble]
            } else if let Some(gutter) = gutter {
                row![gutter, bubble].spacing(16)
            } else {
                row![bubble, Space::new().width(Length::Fill)]
            };
            container(aligned)
                .width(Length::Fill)
                .padding(Padding {
                    top: CONTENT_PAD,
                    bottom: CONTENT_PAD,
                    left: (gutter_width - avatar).max(0.0) / 2.0,
                    right: if editing { 21.0 } else { END_PAD },
                })
                .into()
        }
        MessageStyle::Cards if message.notice.is_none() => {
            let stock = yapfast_core::themes::layout::Cards::default();
            let cards = package_layout.map_or(&stock, |layout| &layout.cards);
            let ground = cards
                .ground
                .map(crate::themes::argb)
                .unwrap_or(theme.raised);
            let padding = cards.padding.unwrap_or(12.0);
            // As in Slint, one card holds a whole group: its first row
            // has the card's top corners and the room above it, its last
            // the bottom corners and the room below, the rows between run
            // on without a seam.
            let first = look.first;
            let end = look.group_end;
            // A card takes the `message` shape, as in Slint: its corners
            // and its border (the theme's `card` shape dresses profile
            // cards, not these).
            let corner = theme.surface_radius("message", 4.0);
            let mut border = theme.surface_border("message", 0.0, 0.0, iced::Color::TRANSPARENT);
            border.radius = iced::border::Radius {
                top_left: if first { corner } else { 0.0 },
                top_right: if first { corner } else { 0.0 },
                bottom_right: if end { corner } else { 0.0 },
                bottom_left: if end { corner } else { 0.0 },
            };
            let outline_fallback = border;
            // A dashed or dotted card border draws instead of the solid one.
            if package_layout.is_some_and(|layout| {
                layout
                    .borders
                    .contains_key(&yapfast_core::themes::layout::BorderPlace::Card)
            }) {
                border.width = 0.0;
            }
            let shadow = cards.shadow.as_ref().map_or_else(
                || theme.surface_shadow("card", iced::Shadow::default()),
                |shadow| iced::Shadow {
                    color: crate::themes::argb(shadow.colour),
                    offset: iced::Vector::new(shadow.x, shadow.y),
                    blur_radius: shadow.blur,
                },
            );
            let mut card_content = row![];
            if let Some(gutter) = gutter {
                card_content = card_content.push(gutter);
            }
            card_content = card_content.push(content);
            // As Slint: the group's card leans by its seed, within the
            // theme's tilt; its words stay straight.
            let lean = cards.tilt.map_or(0.0, |tilt| {
                crate::themes::seeded_lean(crate::themes::slint_seed(&look.group), tilt)
            });
            let card = container(card_content.spacing(if show_gutter { 16 } else { 0 }))
                .padding(Padding {
                    // A row within the group keeps the gap above it inside
                    // the card too.
                    top: if first {
                        padding
                    } else if look.divided() {
                        CONTENT_PAD
                    } else {
                        CONTENT_PAD + theme.spacing().message_gap.unwrap_or(1.0)
                    },
                    // Before the group's end the row's gap is the card's
                    // own (the timeline leaves none under it), so no seam
                    // shows between its rows.
                    bottom: if end {
                        padding
                    } else {
                        CONTENT_PAD + theme.spacing().message_gap.unwrap_or(1.0)
                    },
                    left: padding,
                    right: padding,
                })
                .width(Length::Fill);
            // The row's tint, a theme's highlighter, a mention's edge and the
            // keyboard's lie on the card, as Slint's, not across the row.
            // Lit while pointed at, or while what its bar opened is open, as
            // Slint keeps the active message lit.
            let pointed = hover_bar::lit(ctx, &message.item);
            let highlighter = ctx
                .themes
                .event_effect(
                    &theme.id,
                    yapfast_core::themes::package::art::EventSlot::Row,
                )
                .filter(|_| pointed)
                .map(|event| crate::themes::argb(event.colour));
            let tint = crate::timeline::view::row_ground(ctx, index, look)
                .filter(|tint| highlighter.is_none() || *tint != theme.row_hover);
            let edge = if ctx.lanes.keyed == Some(message.item.as_str()) {
                Some((theme.accent, 3.0))
            } else if look.highlighted {
                Some((theme.accent, 2.0))
            } else {
                None
            };
            let marks = crate::theme_art::CardMarks {
                tint,
                highlighter,
                edge,
            };
            // Where the card's top is above this row: the rows of a group
            // turn about one point, so they line up as one card.
            let pivot = if first {
                0.0
            } else {
                let mut start = index;
                while start > 0
                    && start != crate::timeline::ASIDE
                    && ctx.row_look(start).is_some_and(|look| !look.first)
                {
                    start -= 1;
                }
                (ctx.row_body_top(index) - ctx.row_body_top(start)).max(0.0)
            };
            let card: Element<'a, Message> = if lean != 0.0 {
                crate::theme_art::card_ground(
                    card.into(),
                    Some(ground),
                    shadow,
                    lean,
                    pivot,
                    // A row after the first reaches up under the one
                    // before, so their turned edges leave no seam.
                    if first { 0.0 } else { 2.0 },
                    marks,
                )
            } else {
                // The group's card casts one shadow: a row before its end
                // keeps only the shadow beside it, none across the seam.
                let mut shadow = shadow;
                if !end {
                    shadow.offset.y = 0.0;
                }
                container(crate::theme_art::card_ground(
                    card.into(),
                    None,
                    iced::Shadow::default(),
                    0.0,
                    0.0,
                    0.0,
                    marks,
                ))
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(ground.into()),
                    border: iced::Border {
                        width: 0.0,
                        ..border
                    },
                    shadow,
                    ..Default::default()
                })
                .into()
            };
            let card = crate::theme_art::card_edges(card, border, corner, first, end);
            let card = crate::theme_art::outlined(
                card,
                ctx,
                yapfast_core::themes::layout::BorderPlace::Card,
                "message",
                corner,
                outline_fallback.width,
                outline_fallback.color,
            );
            // The theme's pictures on the card's edges: on its top edge on
            // the group's first row, its bottom edge on its last. A place
            // with several picks one a card.
            let mut card = iced::widget::Stack::with_children([card]);
            for (bottom, tiles) in crate::themes::card_tiles(cards) {
                if (bottom && !end) || (!bottom && !first) || tiles.is_empty() {
                    continue;
                }
                let pick = message.item.bytes().fold(0usize, |hash, byte| {
                    hash.wrapping_mul(31).wrapping_add(byte.into())
                }) % tiles.len();
                if let Some(art) = crate::theme_art::card_art(ctx, &tiles[pick], lean) {
                    card = card.push(art);
                }
                // Tape cut out of the picture lies over it, across the
                // torn edge: half on the board, pinning the card down.
                if let Some(tape) = ctx.themes.card_tape(&theme.id, &tiles[pick])
                    && let Some(art) = crate::theme_art::card_art(ctx, tape, lean)
                {
                    card = card.push(art);
                }
            }
            // The card spans the lane, as Slint's: the gap between cards
            // is the rows' (`top_space`), and a lane at the theme's widest
            // is the card's width.
            let side = if package_layout
                .and_then(|layout| layout.chat_max_width)
                .is_some()
            {
                0.0
            } else {
                16.0
            };
            container(card)
                .width(Length::Fill)
                .padding(Padding {
                    top: 0.0,
                    bottom: 0.0,
                    left: side,
                    right: if editing { 21.0 } else { side },
                })
                .into()
        }
        _ if compact => {
            let mut line = compact::Line::new(
                compact_time(ctx, index, message),
                compact_head(
                    ctx,
                    index,
                    message,
                    avatars && ctx.layout.prefs.display_compact_avatars,
                ),
                content,
                first,
                COMPACT_INDENT,
            );
            if let Some(above) = above {
                let height = message.reply.as_ref().map_or(HEADER_LINE, quote_height);
                line = line.reply(above, spine(ctx, height));
            }
            container(line)
                .width(Length::Fill)
                .padding(Padding {
                    top: CONTENT_PAD,
                    bottom: CONTENT_PAD,
                    left: compact_lead(theme),
                    right: if editing { 21.0 } else { END_PAD },
                })
                .into()
        }
        _ => {
            let mut flat = row![];
            if let Some(gutter) = gutter {
                flat = flat.push(gutter);
            }
            flat = flat.push(content);
            container(flat.spacing(if show_gutter { 16 } else { 0 }))
                .width(Length::Fill)
                .padding(Padding {
                    top: CONTENT_PAD,
                    bottom: CONTENT_PAD,
                    left: (gutter_width - avatar).max(0.0) / 2.0,
                    right: if editing { 21.0 } else { END_PAD },
                })
                .into()
        }
    };
    if !header || compact || message_style != MessageStyle::Flat {
        return lane;
    }
    // The spine from the line above down to the avatar, over the
    // gutter's edge and the space after it.
    let line = message.reply.as_ref().map_or(HEADER_LINE, quote_height);
    stack![
        lane,
        placed(
            spine(ctx, line),
            (gutter_width - avatar) / 2.0 + avatar / 2.0 - 1.0,
            CONTENT_PAD + line / 2.0 - 1.0,
        )
    ]
    .into()
}

/// A notice's mark beside its line, in the middle of the room the avatars
/// have (`avatar`): what it tells of, or AutoMod's face.
fn notice_mark<'a>(
    ctx: crate::ctx::Ctx<'a>,
    notice: &chat::Notice,
    avatar: f32,
) -> Element<'a, Message> {
    use yapfast_core::chat::{Discovery, Stage};
    let theme = ctx.look.theme;
    let (green, red) = (hex(0x3b_a55c), hex(0xed_4245));
    let grey = theme.channel_read;
    let (icon, size, ink) = match &notice.kind {
        NoticeKind::Security { .. } => {
            return placed(
                crate::widgets::Pic::square(automod(), 40.0).radius(20.0),
                (avatar - 40.0) / 2.0,
                2.0,
            );
        }
        NoticeKind::Pinned(_) => (Icon::Pin, 18, grey),
        NoticeKind::Joined(_) | NoticeKind::Followed(_) | NoticeKind::RecipientAdd { .. } => {
            (Icon::NoticeArrow, 16, green)
        }
        NoticeKind::RecipientRemove { .. } => (Icon::NoticeLeave, 16, red),
        NoticeKind::ThreadStarted(_) => (Icon::Thread, 18, grey),
        NoticeKind::Call { missed: true, .. } => (Icon::NoticeMissed, 16, hex(0x99_aab5)),
        NoticeKind::Call { .. } => (Icon::NoticeCall, 16, green),
        NoticeKind::PollResult => (Icon::ChartBar, 16, grey),
        NoticeKind::ChannelNameChange { .. } | NoticeKind::ChannelIconChange => {
            (Icon::Pencil, 16, grey)
        }
        NoticeKind::Boosted { .. } => (Icon::Gem, 16, hex(0xff_73fa)),
        NoticeKind::Discovery { what, .. } => match what {
            Discovery::Removed => (Icon::NoticeCross, 16, red),
            Discovery::Relisted => (Icon::NoticeCheck, 16, green),
            Discovery::FirstWarning | Discovery::LastWarning => {
                (Icon::CircleError, 16, theme.ink(0xea_9800, 0xce_8100))
            }
        },
        NoticeKind::Stage(what) => {
            let ink = theme.ink(0x96_979e, 0x81_828a);
            match what {
                Stage::Started(_) => (Icon::Stage, 24, hex(0x3b_a55c)),
                Stage::Ended(_) | Stage::Topic(_) => (Icon::Stage, 24, ink),
                Stage::Speaker => (Icon::MicArrow, 24, ink),
                Stage::Hand => (Icon::Hand, 24, ink),
            }
        }
    };
    let side = size as f32;
    placed(
        ctx.look.glyph(icon, size, ink),
        (avatar - side) / 2.0,
        2.0 + (line_height(ctx) - side) / 2.0,
    )
}

/// AutoMod's face, over what it says about a server's safety.
fn automod() -> iced::advanced::image::Handle {
    static FACE: std::sync::LazyLock<iced::advanced::image::Handle> =
        std::sync::LazyLock::new(|| {
            iced::advanced::image::Handle::from_bytes(
                &include_bytes!("../../../../assets/images/automod.webp")[..],
            )
        });
    FACE.clone()
}

/// A notice's line, `said`, with the room Discord's client leaves over and
/// under it, and what stands by it: AutoMod's name, or the button that waves
/// at who joined.
fn notice_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
    notice: &'a chat::Notice,
    said: Element<'a, Message>,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let mut lines = column![].width(Length::Fill);
    if let NoticeKind::Security { .. } = &notice.kind {
        let sent = ctx
            .themes
            .marked_time(&theme.id, sent_time(ctx, index, message));
        lines = lines.push(
            row![
                text(tr("AutoMod"))
                    .size(theme.type_size("names", text_size(ctx)))
                    .font(theme.font("names", REGULAR))
                    .color(theme.ink(0x79_8df9, 0x63_74f4)),
                ctx.blurple_tag(tr("\u{2713} OFFICIAL"), 1.0),
                container(time_piece(ctx, index, sent, text_size(ctx) - 4.0, 16.0))
                    .padding(Padding::ZERO.left(4).top(2)),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .height(author_height(ctx)),
        );
    }
    lines = lines.push(said);
    let line: Element<'a, Message> = container(lines).padding([2, 0]).into();
    let NoticeKind::Joined(Some((sticker, picture))) = &notice.kind else {
        return line;
    };
    if index >= crate::timeline::ASIDE || !crate::composer::composer_look(ctx).enabled {
        return line;
    }
    let picture: Element<'a, Message> = match ctx.picture(picture, 24, 24, false) {
        Some(picture) => crate::widgets::Pic::square(picture, 24.0).into(),
        None => Space::new().width(24).height(24).into(),
    };
    let label = row![
        picture,
        text(tr("Wave to say hi!"))
            .size(16)
            .line_height(iced::Pixels(20.0))
            .font(theme.font("body", MEDIUM))
            .color(theme.channel_white),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let grounds = (theme.grey(0x1f, 0x1f), theme.grey(0x29, 0x33));
    let edge = theme.grey(0x0a, 0x29);
    let wave = button(container(label).padding([0, 16]).center_y(40))
        .padding(0)
        .on_press(Message::Timeline(crate::timeline::Event::Wave(
            ctx.row_item(index),
            sticker.clone(),
        )))
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let ground = if lit { grounds.1 } else { grounds.0 };
            button::Style {
                background: Some(ground.into()),
                border: crate::style::edge(edge, 8),
                ..button::Style::default()
            }
        });
    column![line, wave, Space::new().height(2)].into()
}

/// The spine from the middle of a line `line` tall, over a message, to 2 px
/// under it.
fn spine<'a>(ctx: crate::ctx::Ctx<'a>, line: f32) -> Element<'a, Message> {
    let icon = if line > HEADER_LINE {
        Icon::ReplySpineTall
    } else {
        Icon::ReplySpine
    };
    ctx.look.glyph(icon, SPINE, ctx.look.theme.reply_spine).into()
}

/// A collapsed message from a blocked or ignored account.
fn hidden_row<'a>(ctx: crate::ctx::Ctx<'a>, look: &RowLook, blocked: bool) -> Element<'a, Message> {
    let (author, message, show) = if blocked {
        (tr("Blocked user"), tr("Blocked message."), tr("Show it"))
    } else {
        (tr("Ignored user"), tr("Ignored message."), tr("Show"))
    };
    let theme = ctx.look.theme;
    let avatar = crate::timeline::avatar(theme);
    let gutter_width = crate::timeline::gutter(theme);
    let mut content = column![].width(Length::Fill);
    let mut gutter =
        stack![
            Space::new()
                .width(avatar)
                .height(if look.first { avatar } else { 0.0 })
        ];
    if look.first {
        content = content.push(
            container(
                text(author)
                    .size(text_size(ctx))
                    .font(MEDIUM)
                    .color(theme.text)
                    .height(author_height(ctx)),
            )
            .padding(Padding::ZERO.bottom(AUTHOR_GAP)),
        );
        gutter = gutter.push(placed(
            ctx.avatar(None, "?", avatar, avatar / 2.0, 1.0),
            0.0,
            2.0,
        ));
    }
    content = content.push(
        row![
            text(message)
                .size(text_size(ctx))
                .font(ITALIC)
                .color(theme.text),
            button(text(show).size(text_size(ctx)))
                .padding(0)
                .on_press(Message::Timeline(crate::timeline::Event::ShowBlocked(
                    look.item.clone()
                )))
                .style(controls::ink_style(theme.link, theme.text)),
        ]
        .spacing(4)
        .height(line_height(ctx))
        .align_y(Alignment::Center),
    );
    container(row![container(gutter).width(avatar), content].spacing(16))
        .width(Length::Fill)
        .padding(Padding {
            top: CONTENT_PAD,
            bottom: CONTENT_PAD,
            left: (gutter_width - avatar) / 2.0,
            right: END_PAD,
        })
        .into()
}

/// An app's answer still to come, as Discord's client words it: "{app} is
/// thinking…", and once it has waited too long, that it didn't respond.
fn thinking<'a>(ctx: crate::ctx::Ctx<'a>, message: &ChatMessage) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let timed_out = message.timestamp != 0
        && yapfast_core::clock::now_ms() / 1000 >= message.timestamp + THINKING_SECS;
    if timed_out {
        text(tr("The application did not respond"))
            .size(text_size(ctx))
            .color(theme.danger)
            .into()
    } else {
        text(i18n::fill(tr("{} is thinking…"), &[&message.author]))
            .size(text_size(ctx))
            .font(ITALIC)
            .color(theme.muted)
            .into()
    }
}

/// What's left of a message: its author's avatar, a notice's icon, the
/// clock time of a grouped message under the pointer, and the spine
/// that leads a reply's line to its avatar.
fn gutter<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
    look: &RowLook,
    above: f32,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let avatar = crate::timeline::avatar(theme);
    let mut layers =
        stack![
            Space::new()
                .width(avatar)
                .height(if look.first && message.notice.is_none() {
                    if above > 0.0 { avatar + above + 2.0 } else { avatar }
                } else {
                    0.0
                })
        ];
    if let Some(notice) = &message.notice {
        layers = layers.push(notice_mark(ctx, notice, avatar));
    } else if look.first {
        let decoration = ctx
            .state
            .cosmetics
            .decoration(message.decoration.as_deref());
        let pointed = ctx.pointed.message.as_deref() == Some(message.item.as_str());
        // The avatar and its decoration play while any message of the
        // group is pointed at.
        let group = ctx
            .lanes
            .group_pointed(index, ctx.pointed.message.as_deref());
        let face = ctx.face(
            Face::new(message.avatar.as_deref(), &message.author, avatar)
                .decoration(decoration, group)
                .animate(group)
                .illuminated(pointed),
        );
        let face = mouse_area(face)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Timeline(crate::timeline::Event::OpenAuthor(
                look.item.clone(),
            )));
        layers = layers.push(placed(
            crate::widgets::Spot::new(person_menu(ctx, index, message, face), ctx.link_spot)
                .by_press(),
            0.0,
            above + 2.0,
        ));
    } else if hover_bar::lit(ctx, &message.item) {
        // Right-aligned to the avatar's edge.
        let clock = sent_time(ctx, index, message)
            .split_whitespace()
            .find(|word| word.contains(':'))
            .unwrap_or_default();
        layers = layers.push(placed(
            container(
                text(clock)
                    .size(theme.type_size("time", 12.0))
                    .font(theme.font("time", MEDIUM))
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None)
                    // A clock too wide for the gutter, with seconds say,
                    // grows to the left, never into the message.
                    .align_x(Alignment::End),
            )
            .width(avatar)
            .align_x(Alignment::End),
            0.0,
            4.0,
        ));
    }
    container(layers).width(avatar).into()
}

/// What a right click on a message's author (their avatar or name) opens:
/// their menu, where the pointer is, rather than the message's.
fn person_menu<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
    on: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let sender = message.sender.as_str();
    if sender.is_empty() {
        return on.into();
    }
    let user = yapfast_core::discord::sender_user(sender).unwrap_or(sender);
    // The press is in the list's space: the lane's corner, as the press
    // itself notes it, makes it the window's.
    RightPress::new(on, move |at| {
        let (lane, _) = ctx.lane_place(index);
        let origin = iced::Vector::new(lane.left, lane.top);
        Message::PersonMenu(user.to_owned(), at + origin)
    })
    .into()
}

/// How tall a reply's quote is: a picture after its words makes it taller,
/// words in place of the original's are a little lower.
pub fn quote_height(reply: &chat::Reply) -> f32 {
    use chat::Quoted;
    match reply.shows {
        Quoted::Deleted | Quoted::Unloaded | Quoted::Loading => 17.5,
        _ if reply.forwarded || quote_mark(reply).is_some() => 20.0,
        _ => HEADER_LINE,
    }
}

/// The picture after a quote's words, which says what else the original has.
fn quote_mark(reply: &chat::Reply) -> Option<Icon> {
    use chat::Quoted;
    match reply.shows {
        Quoted::Sticker => Some(Icon::StickerSmall),
        Quoted::Command => Some(Icon::SlashBox),
        Quoted::Voice => Some(Icon::Mic),
        Quoted::Attachment => Some(Icon::Image),
        // An original with nothing to quote reads as one with a file.
        Quoted::Words if reply.said.is_empty() && reply.body.is_empty() => Some(Icon::Image),
        _ => None,
    }
}

/// The quote a reply leads with: its author's picture and name, faded, with
/// an "@" when it pings them, then the original's words on one line, or what
/// it has in their place. A click on it jumps to the original, one on its
/// author opens their card.
fn reply_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    look: &'a RowLook,
    reply: &'a chat::Reply,
) -> Element<'a, Message> {
    use chat::Quoted;
    const FADED: f32 = 0.64;
    let theme = ctx.look.theme;
    let size = theme.type_size("small", 14.0);
    let height = quote_height(reply);
    let mut line = row![].align_y(Alignment::Center);
    let after = |child: Element<'a, Message>, room: f32| {
        container(child).padding(Padding::ZERO.right(room))
    };
    // Its author opens their card, and a right press their menu.
    let person = |on: Element<'a, Message>| -> Element<'a, Message> {
        let Some(user) = &reply.user else {
            return on;
        };
        let press = mouse_area(on)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Timeline(crate::timeline::Event::OpenPerson(
                user.clone(),
            )));
        let press = crate::widgets::Spot::new(press, ctx.link_spot).by_press();
        RightPress::new(press, move |at| {
            let (lane, _) = ctx.lane_place(index);
            let origin = iced::Vector::new(lane.left, lane.top);
            Message::PersonMenu(user.clone(), at + origin)
        })
        .into()
    };
    let badge = |icon: Icon| after(ctx.look.glyph(icon, 16, theme.text).into(), 4.0);
    match reply.shows {
        // What isn't there to quote has no author.
        Quoted::Deleted | Quoted::Unloaded | Quoted::Loading => {
            line = line.push(badge(Icon::ReplyBadge));
        }
        Quoted::Joined => {
            line = line.push(after(
                ctx.look
                    .glyph(Icon::ArrowRight, 12, theme.live)
                    .into(),
                4.0,
            ));
        }
        _ if !reply.author.is_empty() => {
            let face = ctx.face(Face::new(
                reply.avatar.as_deref(),
                &reply.author,
                HEADER_AVATAR,
            ));
            line = line.push(after(person(face.into()), 4.0));
            let style = looks::name_look(
                ctx.state.cosmetics.style(reply.style.as_deref()),
                &reply.author,
                ctx.in_server,
                theme.dark,
            );
            let ink = match &style {
                Some(style) if !ctx.in_server => style.colors.first().map(|rgb| hex(*rgb)),
                _ => reply.color.map(hex),
            }
            .unwrap_or_else(|| theme.strong());
            let font = style.as_ref().and_then(crate::looks::NameLook::font);
            let name = if reply.pings {
                format!("@{}", reply.author)
            } else {
                reply.author.clone()
            };
            let name = text(shown_name(&name, font).into_owned())
                .size(theme.type_size("names", 14.0))
                .line_height(iced::Pixels(HEADER_LINE))
                .font(if style.is_some() {
                    style_font(font, 500)
                } else {
                    theme.font("names", MEDIUM)
                })
                .color(iced::Color { a: FADED, ..ink })
                .wrapping(text::Wrapping::None);
            line = line.push(after(
                person(
                    ctx.cover(crate::privacy::Detail::DisplayNames, name)
                        .into(),
                ),
                4.0,
            ));
            // The tag the author wears, its picture smaller than on a
            // message's own line.
            if let Some(tag) = ctx.state.cosmetics.tag(reply.tag.as_ref()) {
                line = line.push(after(
                    crate::tag_card::opens(
                        ctx.tag_chip_with(
                            &tag.text,
                            tag.badge.as_deref(),
                            Chip {
                                size: 12.0,
                                font: SEMIBOLD,
                                height: 16.0,
                                pad: 4.0,
                                radius: 4.0,
                                fill: CHIP,
                                ink: theme.text,
                            },
                            FADED,
                            12.0,
                        ),
                        tag,
                    )
                    .into(),
                    6.0,
                ));
            }
        }
        _ => {}
    }
    if reply.forwarded {
        line = line.push(after(
            ctx.look.glyph(Icon::Forward, 20, theme.text).into(),
            4.0,
        ));
    }
    // What's in the words' place, in italics.
    let instead = match reply.shows {
        Quoted::Deleted => Some(tr("Original message was deleted")),
        Quoted::Unloaded => Some(tr("Message could not be loaded")),
        Quoted::Loading => Some(tr("Loading the original message...")),
        Quoted::Pin => Some(tr("Message pinned.")),
        _ if !look.body.quote.is_empty() => None,
        Quoted::Sticker => Some(tr("Click to see sticker")),
        Quoted::Command => Some(tr("Click to see command")),
        Quoted::Voice => Some(tr("Click to see voice message")),
        Quoted::Components => Some(tr("Click to see message")),
        _ => Some(tr("Click to see attachment")),
    };
    let words: Element<'a, Message> = match instead {
        Some(words) => text(words)
            .size(size)
            .line_height(iced::Pixels(17.5))
            .font(theme.font("small", ITALIC))
            .color(theme.text)
            .wrapping(text::Wrapping::None)
            .into(),
        // They jump with the rest of the line: no link of theirs opens.
        None => crate::widgets::Wrap::new(
            iced::widget::Column::with_children(ctx.body_parts(
                &look.body.quote,
                usize::MAX,
                0,
                Look {
                    size,
                    line_height: HEADER_LINE,
                    ink: theme.text,
                },
                None,
                crate::markdown::Dress {
                    emoji: Some(17.5),
                    cut: true,
                    ..Default::default()
                },
            )),
            Unheard,
        )
        .into(),
    };
    // The words give way to what follows them.
    let words = ctx.cover_preview(&look.body.reply, words);
    line = match quote_mark(reply) {
        Some(icon) => line.push(
            crate::widgets::name_line(words, ctx.look.glyph(icon, 20, theme.text)).spacing(4),
        ),
        None => line.push(words),
    };
    let line = container(line)
        .height(height)
        .align_y(Alignment::Center);
    match &reply.item {
        Some(item) => crate::widgets::Wrap::new(line.width(Length::Fill), ReplyLink(item)).into(),
        None => line.into(),
    }
}

/// What it wraps hears nothing of the pointer.
struct Unheard;

impl crate::widgets::Hooks<Message> for Unheard {
    type State = crate::widgets::Stateless;

    fn update(
        &mut self,
        _: &mut Self::State,
        event: &iced::Event,
        _: crate::widgets::At,
        shell: &mut iced::advanced::Shell<'_, Message>,
        child: &mut crate::widgets::Inner<'_, '_, Message>,
    ) {
        if !matches!(event, iced::Event::Mouse(_) | iced::Event::Touch(_)) {
            child.update(shell);
        }
    }

    fn interaction(
        &self,
        _: &Self::State,
        _: crate::widgets::At,
        _: iced::mouse::Interaction,
    ) -> iced::mouse::Interaction {
        iced::mouse::Interaction::None
    }
}

/// A mouse press follows the quote before a timeline rebuild can lose the
/// release. A finger can still leave the quote or cancel before lifting.
struct ReplyLink<'a>(&'a str);

#[derive(Default)]
struct QuotePress {
    mouse: bool,
    finger: Option<iced::touch::Finger>,
}

impl crate::widgets::Hooks<Message> for ReplyLink<'_> {
    type State = QuotePress;

    fn update(
        &mut self,
        press: &mut QuotePress,
        event: &iced::Event,
        at: crate::widgets::At,
        shell: &mut iced::advanced::Shell<'_, Message>,
        child: &mut crate::widgets::Inner<'_, '_, Message>,
    ) {
        use iced::{Event, mouse, touch};

        // The author's tag has its own action.
        child.update(shell);
        let over = !shell.is_event_captured() && at.cursor.is_over(at.bounds);
        let jump = || {
            Message::Link(
                format!("{}{}", crate::links::JUMP_LINK, self.0),
                Point::ORIGIN,
            )
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                press.mouse = over;
                if over {
                    shell.publish(jump());
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if std::mem::take(&mut press.mouse) =>
            {
                // A link click belongs to the link, even when a plugin listens to the row.
                shell.capture_event();
            }
            Event::Touch(touch::Event::FingerPressed { id, .. }) if over => {
                press.finger = Some(*id);
                shell.capture_event();
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) if press.finger == Some(*id) => {
                press.finger = None;
                if over && matches!(event, Event::Touch(touch::Event::FingerLifted { .. })) {
                    shell.publish(jump());
                }
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn interaction(
        &self,
        _: &QuotePress,
        at: crate::widgets::At,
        child: iced::mouse::Interaction,
    ) -> iced::mouse::Interaction {
        if at.cursor.is_over(at.bounds) && child == iced::mouse::Interaction::None {
            iced::mouse::Interaction::Pointer
        } else {
            child
        }
    }
}

/// An app's answer's line: "Ann used /ping". The person opens their card;
/// a slash command, where one may write, is written in the composer for
/// its list to find.
fn used_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    used: &'a chat::UsedCommand,
) -> Element<'a, Message> {
    use crate::timeline::Event;
    let theme = ctx.look.theme;
    let user = ctx.cover(
        crate::privacy::Detail::DisplayNames,
        text(used.user.as_str())
            .size(theme.type_size("names", 14.0))
            .font(theme.font("names", MEDIUM))
            .color(used.color.map_or(theme.secondary, hex)),
    );
    // Without plugins the cover hands the text back as it is.
    #[allow(
        clippy::useless_conversion,
        reason = "with the plugin system the cover makes an element, without it the text stays text"
    )]
    let user: Element<'a, Message> = if used.sender.is_empty() {
        user.into()
    } else {
        let sender = &used.sender;
        let id = yapfast_core::discord::sender_user(sender).unwrap_or(sender);
        mouse_area(user)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Timeline(Event::OpenPerson(id.to_owned())))
            .into()
    };
    let command = text(used.name.as_str())
        .size(theme.type_size("body", 14.0))
        .font(theme.font("body", MEDIUM));
    let command: Element<'a, Message> = match used.slash.as_deref() {
        // Written in the channel's composer, so not from the thread beside.
        Some(slash)
            if !slash.is_empty()
                && index < crate::timeline::ASIDE
                && crate::composer::composer_look(ctx).enabled =>
        {
            button(command)
                .padding(0)
                .on_press(Message::Timeline(Event::UseCommand(slash.to_owned())))
                .style(controls::ink_style(theme.link, theme.text))
                .into()
        }
        _ => command.color(theme.link).into(),
    };
    let mut line = row![
        ctx.face(Face::new(used.avatar.as_deref(), &used.user, HEADER_AVATAR)),
        user,
        text(tr("used"))
            .size(theme.type_size("small", 14.0))
            .font(theme.font("small", REGULAR))
            .color(theme.muted),
        command,
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if let Some(target) = used.target.as_deref().filter(|target| !target.is_empty()) {
        line = line.push(
            text(i18n::fill(tr("on @{}"), &[&target]))
                .size(theme.type_size("small", 14.0))
                .font(theme.font("small", REGULAR))
                .color(theme.muted),
        );
    }
    container(line)
        .height(HEADER_LINE)
        .align_y(Alignment::Center)
        .clip(true)
        .into()
}

/// Messages' text size, as Accessibility's text size in chat chose it.
pub fn text_size(ctx: crate::ctx::Ctx<'_>) -> f32 {
    // A plugin's text size, while one sets it (`text-size`).
    #[cfg(feature = "plugins")]
    if let Some(size) = ctx
        .plugins_ui
        .and_then(|ui| ui.size(yapfast_core::plugins::ui::Size::TextSize))
    {
        return size;
    }
    ctx.look
        .theme
        .type_size("body", crate::settings::message_size(&ctx.layout.prefs))
}

/// A line of message text: 1.375 times the text, as Discord's
/// `--chat-markup-line-height`: 22 px for its 16 px text.
pub fn line_height(ctx: crate::ctx::Ctx<'_>) -> f32 {
    (text_size(ctx) * 1.375).round()
}

/// The author's line over a group's text: 1.375 times the name, as the
/// text's own lines.
fn author_height(ctx: crate::ctx::Ctx<'_>) -> f32 {
    (ctx.look.theme.type_size("names", text_size(ctx)) * 1.375).round()
}

/// When the message at `index` was sent, on the clock Messages'
/// settings chose.
fn sent_time<'a>(ctx: crate::ctx::Ctx<'a>, index: usize, message: &'a ChatMessage) -> &'a str {
    ctx.row_look(index)
        .map_or(message.time.as_str(), |look| &*look.time)
}

/// What the timeout clock's tooltip says, as Discord's client words it.
pub const TIMED_OUT_TIP: &str =
    "This is only visible to moderators and indicates this user is timed out.";

/// A message's author line with Discord's timeout clock before the name,
/// while the author is timed out and this account may time them out (the
/// core leaves [`ChatMessage::author_timed_out_until`] empty otherwise).
/// Its end is checked when the row is drawn, as Discord's client checks it
/// when it renders the message: nothing wakes for it.
fn timed_out_mark<'a>(
    ctx: crate::ctx::Ctx<'a>,
    message: &ChatMessage,
    line: Element<'a, Message>,
) -> Element<'a, Message> {
    let now = yapfast_core::clock::now_ms();
    if !message
        .author_timed_out_until
        .is_some_and(|until| until > now)
    {
        return line;
    }
    let theme = ctx.look.theme;
    // The member list's clock, in its colour.
    let clock = iced::widget::tooltip(
        ctx.look.glyph(Icon::Clock, 14, theme.danger),
        controls::tip(theme, TIMED_OUT_TIP),
        iced::widget::tooltip::Position::Top,
    )
    .gap(6);
    row![clock, line]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
}

/// A message's author line: the name in its style's font (only the font, in
/// a server) and role colour, the server tag chip, APP for a bot, the time.
fn author_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
) -> Element<'a, Message> {
    let line = author_name_line(ctx, index, message);
    let sent = ctx
        .themes
        .marked_time(&ctx.look.theme.id, sent_time(ctx, index, message));
    // Twice as far from the name and its tags as they are from each other, a
    // pixel lower than its line's middle, on the name's own baseline.
    let time = container(time_piece(ctx, index, sent, text_size(ctx) - 4.0, 16.0))
        .padding(Padding::ZERO.left(4).top(2));
    line.push(time).height(author_height(ctx)).into()
}

/// The time a message's line shows, as a piece of its text a selection
/// takes (its part 1), at `size` on a line `line_height` tall.
fn time_piece<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    sent: String,
    size: f32,
    line_height: f32,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    Piece::new(
        vec![span(sent).font(theme.font("time", MEDIUM))],
        index,
        1,
        Message::Link,
        Message::Select,
    )
    .item(Some(ctx.row_item(index)))
    .size(theme.type_size("time", size), line_height)
    // Discord's dark theme draws the time in its channel list's grey.
    .color(if theme.bonfire {
        theme.channel_read
    } else {
        theme.muted
    })
    .selection(
        ctx.selected(index, 1),
        ctx.lanes.timeline.selecting,
        theme.token_colour("selection", theme.selection),
    )
    .into()
}

/// A Compact message's time: the clock alone, as Discord's client stamps
/// every compact line (its `LT`), at its `.6875rem` against the text's
/// `1rem`, on the text's line.
fn compact_time<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
) -> Element<'a, Message> {
    let sent = sent_time(ctx, index, message);
    // "Yesterday at 9:41 PM" and "20/10/2026 21:41" end in their clock.
    let clock = sent
        .split_whitespace()
        .position(|word| word.contains(':'))
        .and_then(|at| sent.split_whitespace().nth(at))
        .and_then(|word| sent.find(word).map(|start| &sent[start..]))
        .unwrap_or(sent);
    let sent = ctx.themes.marked_time(&ctx.look.theme.id, clock);
    time_piece(ctx, index, sent, text_size(ctx) * 0.6875, line_height(ctx))
}

/// A Compact message's line after its time: the avatar, when shown, at
/// the text's size (Discord's `1em`), then the name and what follows it.
fn compact_head<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
    avatar: bool,
) -> Element<'a, Message> {
    let mut head = row![].spacing(4).align_y(Alignment::Center);
    if avatar {
        let side = text_size(ctx).round();
        let face = ctx.face(Face::new(message.avatar.as_deref(), &message.author, side));
        let face = mouse_area(face)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Timeline(crate::timeline::Event::OpenAuthor(
                ctx.row_item(index),
            )));
        // Discord's `.1em` before it; the 4 after it is the row's.
        head = head.push(
            container(
                crate::widgets::Spot::new(person_menu(ctx, index, message, face), ctx.link_spot)
                    .by_press(),
            )
                .padding(Padding::ZERO.left((side * 0.1).round())),
        );
    }
    head = head.push(timed_out_mark(
        ctx,
        message,
        author_name_line(ctx, index, message).into(),
    ));
    container(head)
        .height(line_height(ctx))
        .align_y(Alignment::Center)
        .into()
}

/// A message's author where it's shown out of the timeline: their name in
/// its style and colour, and the tag they wear.
pub fn plain_author<'a>(ctx: crate::ctx::Ctx<'a>, message: &'a ChatMessage) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let cosmetics = ctx.state.cosmetics;
    let style = looks::name_look(
        cosmetics.style(message.style.as_deref()),
        &message.author,
        ctx.in_server,
        theme.dark,
    );
    let font = style.as_ref().and_then(crate::looks::NameLook::font);
    let ink = match &style {
        Some(style) if !ctx.in_server => style.colors.first().map(|rgb| hex(*rgb)),
        _ => message.color.map(hex),
    }
    .unwrap_or(theme.channel_white);
    let name = ctx
        .layout
        .display_name(ctx.state, &message.sender, &message.author);
    let mut line = row![ctx.cover(
        crate::privacy::Detail::DisplayNames,
        text(shown_name(&name, font).into_owned())
            .size(16)
            .line_height(iced::Pixels(22.0))
            .font(if style.is_some() {
                style_font(font, 500)
            } else {
                theme.font("names", MEDIUM)
            })
            .color(ink)
            .wrapping(text::Wrapping::None),
    )]
    .spacing(4)
    .align_y(Alignment::Center);
    if let Some(tag) = cosmetics.tag(message.tag.as_ref()) {
        line = line.push(ctx.tag_chip(
            &tag.text,
            tag.badge.as_deref(),
            Chip {
                size: 12.0,
                font: SEMIBOLD,
                height: 16.0,
                pad: 4.0,
                radius: 4.0,
                fill: CHIP,
                ink: theme.text,
            },
            1.0,
        ));
    }
    line.into()
}

/// The author's name, with the tags after it, without the time.
fn author_name_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
) -> iced::widget::Row<'a, Message> {
    let theme = ctx.look.theme;
    let cosmetics = ctx.state.cosmetics;
    let mut style = looks::name_look(
        cosmetics.style(message.style.as_deref()),
        &message.author,
        ctx.in_server,
        theme.dark,
    );
    let content = ctx
        .themes
        .content(&theme.id, ctx.layout.theme_content.contains(&theme.id));
    if content
        .is_some_and(|content| content.names.styles == yapfast_core::themes::content::Follow::Theme)
    {
        style = None;
    }
    let color = message.color.map_or(theme.channel_white, hex);
    // Out of a server a whole style shows; its first colour stands in
    // for the effect in a timeline row.
    let mut color = match &style {
        Some(style) if !ctx.in_server => style.colors.first().map_or(color, |rgb| hex(*rgb)),
        _ => color,
    };
    if let Some(names) = content.map(|content| &content.names) {
        color = crate::people::themed_name_colour(names, Some(&message.sender), color, theme);
    }
    // See-through, the name reads over the desktop (`Theme::legible_name`).
    let color = theme.legible_name(color);
    let author = ctx.themes.marked(
        &theme.id,
        yapfast_core::themes::chrome::Place::Author,
        ctx.layout
            .display_name(ctx.state, &message.sender, &message.author),
    );
    let shown_author = shown_name(
        &author,
        style.as_ref().and_then(crate::looks::NameLook::font),
    )
    .into_owned();
    let hover = crate::theme_effects::name_hover_effect(ctx, &shown_author);
    // A name longer than its room (the bubble's share, or the lane, less
    // its time) ends in "…" rather than widening its bubble past it.
    let room = (content_width_of(ctx, index) - NAME_TIME_ROOM).max(48.0);
    let name_size = theme.type_size("names", text_size(ctx));
    let long = shown_author.chars().count() as f32 * name_size * 0.62 > room;
    let name_font = {
        let stock = style_font(style.as_ref().and_then(crate::looks::NameLook::font), 500);
        if style.is_some() {
            stock
        } else {
            theme.font("names", stock)
        }
    };
    let elided: Option<Element<'a, Message>> = long.then(|| {
        let mut words = crate::elide::elide(shown_author.clone())
            .size(name_size)
            .font(name_font)
            .color(color)
            .line_height(author_height(ctx))
            .light(crate::theme_effects::text_light(
                ctx,
                yapfast_core::themes::package::art::TextRole::Names,
            ))
            .shrink();
        if let Some(effect) = hover {
            words = words.hover_effect(effect);
        }
        container(words).max_width(room).into()
    });
    // A gradient role colour runs across the name, letter by letter, as
    // Discord draws it, unless the theme inks names itself; otherwise the
    // one colour.
    let spans = match cosmetics
        .colours(message.color_end)
        .filter(|_| message.color.is_some() && content.is_none())
    {
        Some(end) => crate::looks::gradient_letters(
            &shown_author,
            [color, hex(end.0)],
            end.1.map(hex),
            name_size * 0.6,
        )
        .into_iter()
        .map(|(letter, ink)| span(letter).font(name_font).color(ink))
        .collect(),
        None => vec![span(shown_author).font(name_font)],
    };
    let mut name = Piece::new(spans, index, 0, Message::Link, Message::Select)
        .item(Some(ctx.row_item(index)))
        .size(theme.type_size("names", text_size(ctx)), author_height(ctx))
        .color(color)
        .light(crate::theme_effects::text_light(
            ctx,
            yapfast_core::themes::package::art::TextRole::Names,
        ))
        .starts(false)
        .selection(
            ctx.selected(index, 0),
            ctx.lanes.timeline.selecting,
            theme.token_colour("selection", theme.selection),
        );
    if let Some(effect) = hover {
        name = name.hover_effect(effect);
    }
    // A theme's ransom-note names, for someone with no name style of
    // their own (as Slint).
    let name: Element<'a, Message> = match style
        .is_none()
        .then(|| {
            // Scraps the author line's height (Slint's take its height,
            // a little taller than this line).
            crate::theme_chrome::name_ransom_in(
                ctx,
                &author,
                theme.type_size("names", text_size(ctx)) * 0.85,
                Some(author_height(ctx) + 2.0),
            )
        })
        .flatten()
    {
        Some(ransom) => ransom,
        None => elided.unwrap_or_else(|| name.into()),
    };
    let name = crate::widgets::Spot::new(
        mouse_area(name)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Timeline(crate::timeline::Event::OpenAuthor(
                ctx.row_item(index),
            ))),
        ctx.link_spot,
    )
    .by_press();
    // Underlined under the pointer, as a link is; drawn, with no message.
    let name: Element<'a, Message> = if message.sender.is_empty() {
        name.into()
    } else {
        let under = column![
            // Under the name's letters, and within the line at any size.
            Space::new().height(
                ((author_height(ctx) + text_size(ctx)) / 2.0 + 1.0).min(author_height(ctx) - 1.0)
            ),
            controls::bar(color, Length::Fill, 1),
        ];
        crate::widgets::Hover::new(name, under).into()
    };
    // Streamer mode covers the name with the display names.
    let name = ctx.cover(crate::privacy::Detail::DisplayNames, name);
    let mut line = row![person_menu(ctx, index, message, name)]
        .spacing(4)
        .align_y(Alignment::Center);
    if let Some(tag) = cosmetics.tag(message.tag.as_ref()) {
        let size = text_size(ctx) * 0.75;
        let chip = ctx.tag_chip(
            &tag.text,
            tag.badge.as_deref(),
            Chip {
                size,
                font: SEMIBOLD,
                height: size * 1.3333,
                pad: 4.0,
                radius: 4.0,
                fill: CHIP,
                ink: theme.text,
            },
            1.0,
        );
        line = line.push(crate::tag_card::opens(chip, tag));
    }
    // After the server tag, as Discord's client puts it, in its green
    // (#23a559), which is the theme's live colour on Bonfire.
    if message.new_member {
        line = line.push(ctx.look.glyph(Icon::StarFilled, 14, theme.live));
    }
    // What plugins badge the author with, after Gabbro's own tags.
    #[cfg(feature = "plugins")]
    for chip in crate::plugin_slots::author_badges(ctx, message) {
        line = line.push(chip);
    }
    // OP gives way to the APP tag, as in Discord's client.
    if message.bot {
        line = line.push(ctx.bot_tag(1.0));
    } else if ctx
        .post_author
        .is_some_and(|author| author == message.sender)
    {
        line = line.push(ctx.blurple_tag(tr("OP"), 1.0));
    }
    // A kept deleted row's tag, when its plugin wants one: when it went, on
    // hover.
    #[cfg(feature = "plugins")]
    let line = if message.deleted && ctx.state.retained_look.tag {
        let tip = match ctx.state.retained_at.get(&message.item) {
            Some(at) => chrono::DateTime::from_timestamp_millis(*at as i64)
                .map(|at| {
                    format!(
                        "Deleted at {}",
                        at.with_timezone(&chrono::Local)
                            .format("%H:%M:%S, %d %b %Y")
                    )
                })
                .unwrap_or_else(|| "Deleted".to_owned()),
            None => "Deleted".to_owned(),
        };
        let danger = theme.danger;
        line.push(iced::widget::tooltip(
            container(text("deleted").size(10).font(SEMIBOLD).color(danger))
                .padding([0, 4])
                .height(16)
                .align_y(Alignment::Center)
                .style(move |_| {
                    container::Style::default()
                        .background(iced::Color { a: 0.16, ..danger })
                        .border(iced::Border {
                            radius: 4.0.into(),
                            ..iced::Border::default()
                        })
                }),
            crate::controls::tip(theme, tip),
            iced::widget::tooltip::Position::Top,
        ))
    } else {
        line
    };
    line
}

/// The red of a deleted message the log kept, as Vencord's logger has it.
const LOGGED: iced::Color = iced::Color::from_rgb8(0xf0, 0x47, 0x47);

/// A body that folds, when long messages fold: once it's a few lines past
/// twelve, so Show more never uncovers only a line or two, it's cut to
/// twelve with Show more under it.
fn folding<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let item = ctx.row_item(index);
    let whole = ctx.lanes.timeline.revealed.contains(&fold_key(&item));
    let theme = ctx.look.theme;
    let more = button(
        text(if whole {
            tr("Show less")
        } else {
            tr("Show more")
        })
        .size(text_size(ctx) * 0.875)
        .font(SEMIBOLD),
    )
    .padding(0)
    .on_press(Message::Timeline(crate::timeline::Event::Unfold(item)))
    .style(controls::ink_style(theme.link, theme.text));
    let line = line_height(ctx);
    Fold::new(body, more, !whole, (line * 15.0, line * 12.0, 3.0)).into()
}

/// An invite card's height, for a row worked out before it's built.
pub const INVITE_CARD: f32 = 238.0;
/// Before this thread (by its snowflake, July 2022), Discord counted a
/// thread's messages only up to 50.
const COUNTED_TO_50: u64 = 992_549_565_104_128_000;

/// The card under a message that leads to a thread, as Discord's client
/// draws it: the thread's name and how many messages it has, its newest
/// message under them with how long ago the thread was active. A click
/// opens the thread beside the channel; under the pointer the count is
/// underlined.
fn thread_card<'a>(
    ctx: crate::ctx::Ctx<'a>,
    item: Arc<str>,
    thread: &'a chat::ThreadLink,
    notice: bool,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let lit = ctx.pointed.thread.as_ref() == Some(&item);
    let id = yapfast_core::discord::parse_room(&thread.room)
        .and_then(|(_, id)| id.parse().ok())
        .unwrap_or(u64::MAX);
    let count = text(thread_count(thread.messages, id))
        .size(14)
        .line_height(text::LineHeight::Absolute(18.into()))
        .font(SEMIBOLD)
        .color(theme.link)
        .wrapping(text::Wrapping::None);
    let count: Element<'a, Message> = if lit {
        column![count, controls::bar(theme.link, Length::Fill, 1)]
            .width(Length::Shrink)
            .into()
    } else {
        count.into()
    };
    let top = row![
        crate::elide::elide(thread.name.as_str())
            .size(14)
            .line_height(18.0)
            .font(theme.font("body", SEMIBOLD))
            .color(theme.text),
        count,
    ]
    .spacing(8)
    .width(Length::Shrink)
    .height(18);
    let words = |words: &'a str, ink| {
        crate::elide::elide(words)
            .size(14)
            .line_height(18.0)
            .color(ink)
    };
    let mut bottom = row![].spacing(4).align_y(Alignment::Center);
    match &thread.recent {
        _ if thread.archived => {
            bottom = bottom.push(words(
                tr("There are no recent messages in this thread."),
                theme.text,
            ));
        }
        _ if thread.messages.unwrap_or_default() == 0 => {
            bottom = bottom.push(words(
                tr("There are no messages in this thread yet."),
                theme.text,
            ));
        }
        None => {
            bottom = bottom.push(words(
                tr("There are no recent messages in this thread."),
                theme.text,
            ));
        }
        Some(recent) => {
            let author = &recent.author;
            bottom = bottom
                .push(
                    container(ctx.face(Face::new(
                        Some(author.avatar.as_str()),
                        &author.name,
                        HEADER_AVATAR,
                    )))
                    .padding(Padding::ZERO.right(4)),
                )
                .push(
                    ctx.cover(
                        crate::privacy::Detail::DisplayNames,
                        text(author.name.as_str())
                            .size(14)
                            .line_height(text::LineHeight::Absolute(18.into()))
                            .color(author.color.map_or(theme.text, hex).scale_alpha(0.64))
                            .wrapping(text::Wrapping::None),
                    ),
                );
            if let Some(tag) = ctx.state.cosmetics.tag(recent.tag.as_ref()) {
                let size = 12.0 * 0.9;
                bottom = bottom.push(ctx.tag_chip(
                    &tag.text,
                    tag.badge.as_deref(),
                    Chip {
                        size,
                        font: SEMIBOLD,
                        height: size * 1.3333,
                        pad: 4.0,
                        radius: 4.0,
                        fill: CHIP,
                        ink: theme.text,
                    },
                    1.0,
                ));
            }
            bottom = bottom
                .push(ctx.cover_preview(&recent.text, words(recent.text.as_str(), theme.text)));
        }
    }
    if !thread.archived && thread.messages.unwrap_or_default() > 0 {
        let ago = thread_ago(thread.active_ms, ctx.minute * 1000);
        bottom = bottom.push(
            container(
                text(ago)
                    .size(14)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None),
            )
            .padding(Padding::ZERO.left(4)),
        );
    }
    // As wide as its lines, up to its widest: the name and the newest
    // message are cut to the room the count and the time leave them. Their
    // text would have it fill its room.
    // A row's parts widen it as they're pushed: shrunk after them.
    let bottom = container(bottom.width(Length::Shrink))
        .height(18)
        .align_y(Alignment::Center);
    let face = column![top, bottom].spacing(2).width(Length::Shrink);
    // Discord's dark card is a step above the chat in a line a step above
    // that.
    let (ground, edge) = if theme.bonfire {
        (theme.ink(0x242429, 0x0a0a0c), theme.ink(0x323237, 0x262629))
    } else {
        (theme.raised, theme.edge)
    };
    let card = button(face)
        .padding(8)
        .width(Length::Shrink)
        .on_press(Message::Thread(crate::thread::Event::Open(
            thread.room.clone(),
        )))
        .style(controls::outlined_lit_style(
            ground, ground, edge, edge, 4.0,
        ));
    let card = mouse_area(
        container(card)
            .width(Length::Shrink)
            .max_width(THREAD_WIDTH),
    )
    .on_enter(Message::Timeline(crate::timeline::Event::PointThread(
        item.clone(),
        true,
    )))
    .on_exit(Message::Timeline(crate::timeline::Event::PointThread(
        item, false,
    )));
    container(card)
        .width(Length::Shrink)
        .padding(Padding::ZERO.top(if notice { 0 } else { 8 }))
        .into()
}

/// A thread's count on its card, as Discord's client words it: "See
/// Thread" before any message, and "50+" for an old thread Discord stopped
/// counting.
fn thread_count(messages: Option<u64>, id: u64) -> String {
    let words = match messages.unwrap_or_default() {
        0 => tr("See Thread").to_owned(),
        50.. if id <= COUNTED_TO_50 => tr("50+ Messages").to_owned(),
        100_000.. => tr("100k+ Messages").to_owned(),
        count => i18n::trn("{n} Message", "{n} Messages", count as usize),
    };
    format!("{words} \u{203a}")
}

/// How long ago a thread was last active, as its card says it: "1m ago"
/// for anything under two minutes, the date past a year of 30-day months.
fn thread_ago(at_ms: u64, now_ms: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let seconds = now_ms.saturating_sub(at_ms) / 1000;
    match seconds {
        0..MINUTE => tr("1m ago").into(),
        MINUTE..HOUR => i18n::fill(tr("{}m ago"), &[&(seconds / MINUTE)]),
        HOUR..DAY => i18n::fill(tr("{}h ago"), &[&(seconds / HOUR)]),
        _ if seconds < 30 * DAY => i18n::fill(tr("{}d ago"), &[&(seconds / DAY)]),
        _ if seconds < 360 * DAY => tr(">30d ago").into(),
        _ => yapfast_core::clock::day(at_ms / 1000),
    }
}

/// Shows attachment upload progress, a paused send, or controls for a failed send.
fn delivery_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    message: &ChatMessage,
) -> Option<Element<'a, Message>> {
    use crate::composer::Event;
    let theme = ctx.look.theme;
    let (words, retry, cancel): (Cow<'_, str>, _, _) = match message.delivery {
        chat::Delivery::Sent => return None,
        chat::Delivery::Sending if message.attachments.is_empty() => return None,
        chat::Delivery::Sending => (tr("Sending...").into(), false, true),
        // Discord's client words a finished upload "Processing..." until the
        // message arrives.
        chat::Delivery::Uploading(100) => (tr("Processing...").into(), false, false),
        chat::Delivery::Uploading(percent) => (
            i18n::fill(tr("Uploading... {}%"), &[&percent]).into(),
            false,
            false,
        ),
        chat::Delivery::Waiting => (
            tr("Not sent yet. Gabbro sends it when the connection returns.").into(),
            false,
            true,
        ),
        // An app's command, whose row says why.
        chat::Delivery::Failed if message.item.starts_with("c:") => {
            (tr("Not sent.").into(), true, true)
        }
        chat::Delivery::Failed => (
            tr("Not sent. The server refused this message.").into(),
            true,
            true,
        ),
    };
    let failed = message.delivery == chat::Delivery::Failed;
    let mut line = row![
        text(words)
            .size(theme.type_size("small", 13.0))
            .font(theme.font("small", REGULAR))
            .color(if failed { theme.danger } else { theme.muted })
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if let chat::Delivery::Uploading(percent) = message.delivery {
        line = line.push(
            progress_bar(0.0..=100.0, f32::from(percent))
                .length(96.0)
                .girth(4.0)
                .style(move |_| progress_bar::Style {
                    background: theme.accent_soft.into(),
                    bar: theme.accent.into(),
                    border: iced::border::rounded(2),
                }),
        );
    }
    let item = &message.item;
    if retry {
        line = line.push(
            controls::action(
                theme,
                tr("Retry"),
                controls::Kind::Ghost,
                Some(Message::Write(Event::Retry(item.clone()))),
            )
            .small(),
        );
    }
    if cancel {
        line = line.push(
            controls::action(
                theme,
                tr("Cancel"),
                controls::Kind::Ghost,
                Some(Message::Write(Event::CancelSend(item.clone()))),
            )
            .small(),
        );
    }
    Some(line.into())
}

/// A forwarded message's footer, as Discord's client words where the
/// original came from: from this server, its channel (`#general`); from
/// another server this account is in, or a channel of this one it doesn't
/// list, that server's icon and name; then `•` and when the original was
/// sent, and a chevron. Clicking it opens the original. A forward from a
/// DM, or from a channel this account can't read, has none.
fn forward_footer<'a>(
    ctx: crate::ctx::Ctx<'a>,
    look: &'a RowLook,
    origin: &'a chat::ForwardOrigin,
) -> Option<Element<'a, Message>> {
    let theme = ctx.look.theme;
    let state = ctx.state;
    let room = state.rooms.iter().find(|room| room.id == origin.room);
    if room.is_some_and(|room| room.direct) {
        return None;
    }
    let server = match room {
        Some(room) => state
            .servers
            .iter()
            .find(|server| server.channels.contains(&room.id)),
        None => yapfast_core::discord::parse_room(&origin.room)
            .filter(|(guild, _)| *guild != yapfast_core::discord::DM_GUILD)
            .and_then(|(guild, _)| {
                let id = yapfast_core::discord::server_id(guild);
                state.servers.iter().find(|server| server.id == id)
            }),
    }?;
    let same_server = state
        .selected
        .as_ref()
        .is_some_and(|open| server.channels.contains(open));
    let (icon, label) = match room {
        Some(room) if same_server => {
            if room.locked {
                return None;
            }
            let label = if room.parent.is_some() {
                format!("\"{}\"", room.name)
            } else if room.voice {
                room.name.clone()
            } else {
                format!("#{}", room.name)
            };
            (None, label)
        }
        _ => (
            Some(ctx.avatar(server.icon.as_deref(), &server.name, 16.0, 5.0, 1.0)),
            server.name.clone(),
        ),
    };
    let can_jump = match room {
        Some(room) => !room.locked,
        None => state.discord_online && !state.preview,
    };
    let label = match look.forward_time.as_deref() {
        Some(time) => format!("{label}  \u{2022}  {time}"),
        None => label,
    };
    let mut line = row![].spacing(6).align_y(Alignment::Center);
    if let Some(icon) = icon {
        line = line.push(icon);
    }
    let line = line
        .push(
            text(label)
                .size(theme.type_size("small", 12.0))
                .font(theme.font("small", MEDIUM))
                .wrapping(text::Wrapping::None),
        )
        .push(ctx.look.glyph(Icon::ChevronRight, 14, theme.muted));
    Some(
        button(line)
            .padding(0)
            .on_press_maybe(can_jump.then(|| {
                Message::Timeline(crate::timeline::Event::JumpInRoom {
                    room: origin.room.clone(),
                    item: origin.item.clone(),
                })
            }))
            .style(controls::ink_style(theme.muted, theme.text))
            .into(),
    )
}

/// As Discord's client marks an answer only this account sees.
fn ephemeral_line<'a>(ctx: crate::ctx::Ctx<'a>, message: &ChatMessage) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let preview = ctx.state.preview;
    let dismiss = button(
        text(tr("Dismiss message"))
            .size(theme.type_size("small", 12.0))
            .font(theme.font("small", REGULAR)),
    )
    .padding(0)
    .on_press_maybe(
        (!preview).then(|| Message::Write(crate::composer::Event::Dismiss(message.item.clone()))),
    )
    .style(controls::ink_style(
        if preview { theme.muted } else { theme.link },
        theme.text,
    ));
    row![
        ctx.look.glyph(Icon::Eye, 16, theme.muted),
        text(tr("Only you can see this ·"))
            .size(theme.type_size("small", 12.0))
            .font(theme.font("small", REGULAR))
            .color(theme.muted),
        dismiss,
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

/// Where a log's (`irc`) text column starts in its row, as Slint's
/// `column-left`: the chat's padding, the time, the nick and the separator,
/// 6 px apart. `None` outside a log, or for a notice.
pub fn irc_column_left(ctx: crate::ctx::Ctx<'_>, message: &ChatMessage) -> Option<f32> {
    if message.notice.is_some() {
        return None;
    }
    irc_left(
        ctx.themes.package_layout(&ctx.look.theme.id)?,
        ctx.look.theme,
        text_size(ctx),
    )
}

/// [`irc_column_left`] for a log's messages, from the theme's layout and
/// the messages' text size; `None` outside a log.
pub fn irc_left(
    layout: &yapfast_core::themes::layout::Layout,
    theme: &crate::theme::Theme,
    text_size: f32,
) -> Option<f32> {
    if layout.messages != Some(MessageStyle::Irc) {
        return None;
    }
    let time = layout.irc.time_width.unwrap_or(64.0);
    let nick = layout.irc.nick_width.unwrap_or(112.0);
    let rule = layout.irc.rule == Some(true);
    let separator = layout
        .irc
        .separator
        .clone()
        .unwrap_or_else(|| if rule { "│".into() } else { String::new() });
    let lead = theme.spacing().chat_padding.unwrap_or(END_PAD);
    // A separator is a glyph or two of the log's monospaced face.
    let sep = separator.chars().count() as f32 * text_size * 0.6;
    let gaps = if time > 0.0 { 6.0 } else { 0.0 } + 6.0 + if sep > 0.0 { 6.0 } else { 0.0 };
    Some(lead + if time > 0.0 { time } else { 0.0 } + nick + sep + gaps)
}

/// Discord's Compact display: its text column, 5rem in, starts 4rem past
/// the line's own start (`--custom-message-margin-compact-indent` less
/// the 1rem the time starts at).
pub const COMPACT_INDENT: f32 = 64.0;

/// Whether messages show in Discord's Compact display: chosen in
/// Accessibility, under a theme that lays messages out as Discord does
/// (a log's, bubbles' or cards' layout is the theme's own).
pub fn compact_display(
    prefs: &crate::layout::Prefs,
    layout: Option<&yapfast_core::themes::layout::Layout>,
) -> bool {
    prefs.message_display_compact
        && layout
            .and_then(|layout| layout.messages)
            .is_none_or(|style| style == MessageStyle::Flat)
}

/// [`compact_display`] for the window's theme.
pub fn compact(ctx: crate::ctx::Ctx<'_>) -> bool {
    compact_display(
        &ctx.layout.prefs,
        ctx.themes.package_layout(&ctx.look.theme.id),
    )
}

/// Where a Compact line starts: the gutter's side padding, Discord's 1rem.
pub fn compact_lead(theme: &crate::theme::Theme) -> f32 {
    theme
        .spacing()
        .chat_padding
        .unwrap_or((crate::timeline::GUTTER - crate::timeline::AVATAR) / 2.0)
}

/// Where a Compact message's text column starts in its row, which its
/// wrapped lines, pictures and embeds keep to; `None` for a notice.
pub fn compact_left(theme: &crate::theme::Theme, message: &ChatMessage) -> Option<f32> {
    message
        .notice
        .is_none()
        .then(|| compact_lead(theme) + COMPACT_INDENT)
}

/// The room row `row`'s content has across: its timeline's width but
/// the gutter and the room kept for its actions; in a log, from its text
/// column on.
pub fn content_width_of(ctx: crate::ctx::Ctx<'_>, row: usize) -> f32 {
    let (lane, _) = ctx.lane_place(row);
    if let Some(left) = ctx.row_message(row).and_then(|message| {
        irc_column_left(ctx, message).or_else(|| {
            compact(ctx)
                .then(|| compact_left(ctx.look.theme, message))
                .flatten()
        })
    }) {
        return (lane.width - left - END_PAD).max(0.0);
    }
    let width = (lane.width - crate::timeline::gutter(ctx.look.theme) - END_PAD).max(0.0);
    // In a theme's bubbles, what's sized from the room (pictures, embeds)
    // fits inside the bubble: its share of the lane, less its padding. A
    // picture wider than that widened the bubble's words past it.
    let layout = ctx.themes.package_layout(&ctx.look.theme.id);
    match layout.filter(|layout| layout.messages == Some(MessageStyle::Bubbles)) {
        Some(layout) => {
            let (across, _) = layout
                .bubbles
                .padding
                .unwrap_or(yapfast_core::themes::layout::BUBBLE_PADDING);
            let share = layout.bubbles.max_width.map_or(width, |share| {
                let lane = layout
                    .chat_max_width
                    .unwrap_or(960.0)
                    .min(lane.width.max(1.0));
                (lane * share / 100.0).max(120.0)
            });
            (width.min(share) - 2.0 * across).max(0.0)
        }
        None => width,
    }
}

/// Whether `message` is being edited in place, where the field needs the
/// whole lane.
fn editing_row(ctx: crate::ctx::Ctx<'_>, message: &yapfast_core::chat::ChatMessage) -> bool {
    ctx.composer.editing.as_deref() == Some(message.item.as_str())
}
