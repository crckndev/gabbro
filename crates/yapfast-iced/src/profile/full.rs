//! The full profile: the card down its left, and on the right the tabs,
//! Board, Activity, Wishlist and what's shared, each with Discord's words
//! while it's empty and rows the shape of what's coming while Discord
//! hasn't said.

use std::collections::HashSet;

use crate::widgets::scroll_view;
use iced::{
    Alignment, Color, Element, Length, Padding, Size,
    widget::{Column, Space, button, column, container, mouse_area, row, stack, text, tooltip},
};
use yapfast_core::chat::{Presence, ProfileGame, ProfileWidget, Wishlist};

use super::{
    Event, Mode, Shown,
    look::{Inks, Tab, time_ago},
};
use crate::{
    app::Message,
    controls::{Kind, action, lit_style, placed},
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    pictures::{Icon, Mark, initials},
    style::{faded, rounded, scrollbar},
    theme::rgb,
    widgets::Pic,
};
use yapfast_core::i18n::{self, tr};

/// A line of the card's words, wrapped.
fn note<'a>(ink: Color, words: &'a str) -> Element<'a, Message> {
    text(words).size(13).color(ink).into()
}

/// A mutual server or friend; a click goes there.
fn list_row<'a>(
    face: Element<'a, Message>,
    name: &'a str,
    detail: Option<&'a str>,
    inks: &Inks,
    message: Message,
) -> Element<'a, Message> {
    let mut words = column![
        text(name)
            .size(16)
            .line_height(iced::Pixels(20.0))
            .font(MEDIUM)
            .color(inks.ink)
            .wrapping(text::Wrapping::None)
    ];
    if let Some(detail) = detail {
        words = words.push(text(detail).size(12).color(inks.ink3));
    }
    let hover = inks.hover;
    let height = 48.0;
    mouse_area(
        button(
            container(
                row![face, words.width(Length::Fill)]
                    .spacing(10)
                    .align_y(Alignment::Center),
            )
            .height(Length::Fill)
            .align_y(Alignment::Center),
        )
        .padding([0, 4])
        .height(height)
        .width(Length::Fill)
        .on_press(message)
        .style(crate::controls::lit_style(None, hover, 4.0)),
    )
    .interaction(iced::mouse::Interaction::Pointer)
    .into()
}

/// The full profile at its size.
pub(super) fn full_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    let look = &shown.look;
    let inks = crate::profile::inks(ctx, look, Mode::Side);
    // `UserProfileModalV2`: the card's column, 48 px in from the top left (32
    // in a small window), then the tabs 32 px from it; both run to the foot.
    let window = ctx.look.window.width;
    let inset = if window >= 1025.0 { 48.0 } else { 32.0 };
    let gap = 32.0;
    let side_width = (window * 0.455 - 43.68).clamp(300.0, 400.0).min(width * 0.6);
    let card = yapfast_core::themes::package::art::ArtSurface::Card;
    let side_body = crate::profile::body::profile_body(ctx, shown, Mode::Side, side_width, true, None);
    // As Slint's: the spread's left column is the profile card, large, and
    // a theme's card art (Zine's paper, Bubblegum's holo) lies on it at its
    // own size, under its words, not on the whole spread.
    let side_body = match (!inks.themed)
        .then(|| crate::theme_art::art_under(ctx, card))
        .flatten()
    {
        Some(art) => iced::widget::Stack::with_children([side_body])
            .push_under(art)
            .into(),
        None => side_body,
    };
    let side = container(side_body)
        .width(side_width)
        .height(Length::Fill)
        .clip(true);
    let side: Element<'a, Message> = if ctx.look.theme.bonfire || inks.themed {
        // The ground runs on under the window's foot, so only its top
        // corners are round.
        crate::widgets::CardGround {
            rim: 0.0,
            radius: 16.0,
            edge: inks.rim,
            ground: [inks.start, inks.end],
            head: 140.0,
            foot: 0.0,
            fade: None,
            square_foot: true,
        }
        .under(side)
        .into()
    } else {
        side.style(super::preview_style(inks, ctx.look.theme)).into()
    };
    // Its faint outline, and the shadow it throws on the window.
    let line = inks.pill_edge;
    let side = container(side).style(move |_| container::Style {
        border: iced::Border {
            color: line,
            width: 1.0,
            radius: crate::style::corners([16.0, 16.0, 0.0, 0.0]),
        },
        ..Default::default()
    });
    let side = mouse_area(crate::profile::cosmetic::dressed(
        ctx,
        shown,
        Mode::Side,
        side_width,
        side.into(),
    ));
    let side: Element<'a, Message> = side
        .on_enter(Message::Profile(Event::Pointed(true)))
        .on_exit(Message::Profile(Event::Pointed(false)))
        .into();
    // The spread's own tape holds it down; the card inside it takes none
    // (it floated as a stray stub over the spread's top).
    let tab = crate::profile::profile_tab(ctx, look);
    let mut tabs = row![].spacing(32);
    let chosen_ink = if inks.themed {
        inks.strong
    } else {
        ctx.look.theme.ink(0x798df9, 0x6374f4)
    };
    for entry in &look.tabs {
        let label = match entry {
            Tab::Board => tr("Board"),
            Tab::Activity => tr("Activity"),
            Tab::Wishlist => tr("Wishlist"),
            Tab::Friends => look.friends_label.as_str(),
            Tab::Servers => look.servers_label.as_str(),
        };
        let face = crate::controls::tab(
            crate::controls::Tab {
                label,
                chosen: *entry == tab,
                ink: if *entry == tab { chosen_ink } else { inks.strong },
                rest: inks.link,
                bar: chosen_ink,
                height: 28.0,
                rest_font: SEMIBOLD,
                reduced_motion: ctx.layout.reduced_motion(),
            },
            Message::Profile(Event::Tab(*entry)),
        );
        tabs = tabs.push(face);
    }
    let line = inks.pill_edge;
    let (rest, lit) = (inks.pill, inks.tile_hover);
    let close = button(ctx.look.glyph(Icon::X, 16, inks.strong).boxed(32))
        .padding(0)
        .width(32)
        .height(32)
        .on_press(Message::Profile(Event::Close))
        .style(move |_, status| button::Style {
            background: Some(
                if crate::controls::lights(status) {
                    lit
                } else {
                    rest
                }
                .into(),
            ),
            border: crate::style::edge(line, 8.0),
            ..Default::default()
        });
    let rule_ink = inks.edge;
    let rule = container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(move |_| rounded(rule_ink, 0));
    let page = tab_page(ctx, shown, tab, &inks);
    let right = column![
        column![tabs.wrap().vertical_spacing(2), rule],
        container(page).padding(Padding::ZERO.top(10))
    ]
        .padding(Padding {
            top: 20.0,
            bottom: 0.0,
            ..Padding::ZERO
        })
        .width(Length::Fill)
        .height(Length::Fill);
    let edge = if ctx.look.theme.bonfire {
        ctx.look.theme.border_normal()
    } else {
        ctx.look.theme.edge
    };
    // The spread is a dialog, as Slint's `ProfileModal`: a theme's dialog
    // art on its ground, under its words, and any tape on its top edge.
    let dialog = yapfast_core::themes::package::art::ArtSurface::Dialog;
    let body: Element<'a, Message> = row![side, right]
        .spacing(gap)
        .padding(Padding {
            top: inset,
            left: inset,
            right: inset - 8.0,
            bottom: 0.0,
        })
        .into();
    let body = match (!inks.themed)
        .then(|| crate::theme_art::art_under(ctx, dialog))
        .flatten()
    {
        Some(art) => iced::widget::Stack::with_children([body])
            .push_under(art)
            .into(),
        None => body,
    };
    let framed: Element<'a, Message> = if ctx.look.theme.bonfire || inks.themed {
        container(
            crate::widgets::CardGround {
                rim: 0.0,
                radius: 15.0,
                edge: inks.window,
                ground: inks.window,
                head: 0.0,
                foot: 0.0,
                fade: Some(300.0),
                square_foot: false,
            }
            .under(container(body).width(Length::Fill).height(Length::Fill)),
        )
        .padding(1)
        .width(width)
        .height(height)
        .style(move |_| container::Style {
            border: crate::style::edge(edge, 16.0),
            ..Default::default()
        })
        .into()
    } else {
        let dialog_inks = Inks::new(ctx.look.theme, None, inks.ground);
        container(body)
            .width(width)
            .height(height)
            .style(super::frame_style(
                dialog_inks,
                ctx.look.theme,
                edge,
                16.0,
                true,
            ))
            .into()
    };
    let framed: Element<'a, Message> = stack![
        framed,
        container(close)
            .width(width)
            .align_x(Alignment::End)
            .padding(8),
    ]
    .into();
    match (!inks.themed)
        .then(|| crate::theme_art::art_pins(ctx, dialog))
        .flatten()
    {
        Some(tape) => iced::widget::Stack::with_children([framed])
            .push(tape)
            .into(),
        None => framed,
    }
}

/// A tab's page: rows the shape of what's coming while Discord hasn't
/// said, its words while there's nothing, else what it shows.
pub(super) fn tab_page<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    tab: Tab,
    inks: &Inks,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let blank = match tab {
        Tab::Activity => {
            look.activities.is_empty()
                && profile.recent.is_empty()
                && crate::people::voice_spot(ctx.state, &profile.id).is_none()
        }
        Tab::Friends => profile.friends.is_empty(),
        Tab::Servers => profile.servers.is_empty(),
        Tab::Board | Tab::Wishlist => false,
    };
    let loading = blank
        && if tab == Tab::Activity {
            !look.recent_known
        } else {
            !look.mutuals_known
        };
    if loading {
        return skeleton_rows(ctx, tab == Tab::Servers);
    }
    if blank {
        return empty_tab(ctx, shown, tab, inks);
    }
    let content: Element<'a, Message> = match tab {
        Tab::Activity => activity_tab(ctx, shown, inks),
        Tab::Board => board_tab(ctx, shown, inks),
        Tab::Wishlist => wishlist_tab(ctx, shown, inks),
        Tab::Friends => {
            // Gabbro's own: a search over a long list of mutual friends,
            // by name; a right click opens someone's menu, as anywhere.
            let search = ctx.profiles.friend_search.trim().to_lowercase();
            let mut list = column![].spacing(2);
            if profile.friends.len() > 8 {
                list = list.push(
                    container(
                        iced::widget::text_input(
                            tr("Search mutual friends"),
                            &ctx.profiles.friend_search,
                        )
                        .on_input(|words| Message::Profile(Event::FriendSearch(words)))
                        .size(14)
                        .padding([6, 10]),
                    )
                    .padding(Padding {
                        bottom: 8.0,
                        ..Padding::ZERO
                    }),
                );
            }
            for (index, friend) in profile.friends.iter().enumerate() {
                if !crate::profile::friend_found(&search, &friend.name) {
                    continue;
                }
                let presence = look.presences.get(index).copied();
                let face = list_face(
                    ctx,
                    friend.avatar.as_deref(),
                    &friend.name,
                    true,
                    presence,
                    inks,
                );
                let id = friend.id.clone();
                list = list.push(crate::widgets::RightPress::new(
                    list_row(
                        face,
                        &friend.name,
                        None,
                        inks,
                        Message::Profile(Event::Friend(friend.id.clone())),
                    ),
                    move |at| Message::PersonMenu(id.clone(), at),
                ));
            }
            list.into()
        }
        Tab::Servers => {
            let mut list = column![].spacing(2);
            for server in &profile.servers {
                let face = list_face(ctx, server.icon.as_deref(), &server.name, false, None, inks);
                list = list.push(list_row(
                    face,
                    &server.name,
                    server.nick.as_deref(),
                    inks,
                    Message::Profile(Event::Server(server.id.clone())),
                ));
            }
            list.into()
        }
    };
    let content = container(content).width(Length::Fill).padding(Padding {
        right: 16.0,
        bottom: 16.0,
        ..Padding::ZERO
    });
    scroll_view(content)
        .height(Length::Fill)
        .on_scroll(|viewport| {
            Message::Profile(Event::TabScrolled(
                viewport.absolute_offset().y,
                viewport.bounds().height,
            ))
        })
        .style(scrollbar(ctx.look.theme))
        .into()
}

/// Rows the shape of what's coming, as Discord's client shows while it
/// waits: round faces for people, rounded squares for servers.
fn skeleton_rows<'a>(ctx: crate::ctx::Ctx<'a>, servers: bool) -> Element<'a, Message> {
    let shimmer = ctx.look.theme.shimmer;
    let bone = move |width: f32, height: f32, radius: f32| {
        container(Space::new())
            .width(width)
            .height(height)
            .style(move |_| rounded(shimmer, radius))
    };
    let mut rows = column![].spacing(12).padding(Padding {
        top: 12.0,
        ..Padding::ZERO
    });
    for line in [180.0, 140.0, 210.0, 120.0, 170.0, 150.0] {
        rows = rows.push(
            row![
                bone(40.0, 40.0, if servers { 12.0 } else { 20.0 }),
                column![bone(line, 12.0, 6.0), bone(line * 0.6, 10.0, 5.0)].spacing(8),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }
    rows.into()
}

/// Discord's words for an empty tab; a bot's profile words its servers
/// as the client's does.
fn empty_tab<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    tab: Tab,
    inks: &Inks,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let (heading, body) = match tab {
        Tab::Activity if look.own => (
            tr("You don't have any activity here").to_owned(),
            tr(
                "Connect your accounts to share your in-game status and activity. You're in control of what you share.",
            ),
        ),
        Tab::Activity => (
            i18n::fill(
                tr("{} doesn't have any activity to share here"),
                &[&profile.name],
            ),
            tr(
                "Looks like this profile is still a work in progress - send them a message to say hi!",
            ),
        ),
        Tab::Friends => (
            tr("You don't have any friends in common").to_owned(),
            tr("No mutual friends yet - perfect time to make a new connection"),
        ),
        _ if look.bot => (String::new(), tr("No servers in common")),
        _ => (
            tr("You don't have any servers in common").to_owned(),
            tr(
                "Time to impress them with your taste...drop an invite link to your favorite server",
            ),
        ),
    };
    let mut words = column![].spacing(8).align_x(Alignment::Center);
    if !heading.is_empty() {
        words = words.push(
            text(heading)
                .size(16)
                .font(BOLD)
                .color(inks.ink)
                .align_x(Alignment::Center),
        );
    }
    words = words.push(
        text(body)
            .size(14)
            .color(inks.ink2)
            .align_x(Alignment::Center),
    );
    if tab == Tab::Activity && !look.own && look.can_message {
        let icon = ctx
            .look
            .icon(Icon::MessageCircle, 16, rgb(ctx.look.theme.text));
        words = words.push(
            container(
                action(
                    ctx.look.theme,
                    tr("Message"),
                    Kind::Plain,
                    Some(Message::Profile(Event::Message(profile.id.clone()))),
                )
                .icon(icon),
            )
            .padding(Padding {
                top: 12.0,
                ..Padding::ZERO
            }),
        );
    }
    container(words)
        .padding([0, 32])
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .align_x(Alignment::Center)
        .into()
}

/// What they're doing, and what they did lately from Discord's outbox.
fn activity_tab<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let mut list = column![].spacing(8);
    // The call they're in comes first, as Discord's Activity tab has it.
    if let Some(card) = crate::profile::activity::voice_card(ctx, &profile.id, look.own, inks, false) {
        list = list.push(activity_tile(card, inks));
    }
    for activity in &look.activities {
        list = list.push(activity_tile(
            crate::profile::activity::activity_card_view(ctx, activity, inks, None, true, look.bot),
            inks,
        ));
    }
    if !profile.recent.is_empty() {
        list = list.push(
            text(tr("Recent activity"))
                .size(12)
                .font(MEDIUM)
                .color(inks.ink2),
        );
    }
    let tile = inks.tile;
    for entry in &profile.recent {
        let mut lines = column![
            text(entry.title.as_str())
                .size(14)
                .font(SEMIBOLD)
                .color(inks.ink)
                .wrapping(text::Wrapping::None)
        ]
        .spacing(2)
        .width(Length::Fill);
        if !entry.subtitle.is_empty() {
            lines = lines.push(
                text(entry.subtitle.as_str())
                    .size(13)
                    .color(inks.ink2)
                    .wrapping(text::Wrapping::None),
            );
        }
        if let Some(at) = entry.at {
            let music = if entry.music { "\u{266b} " } else { "" };
            // A game: a controller before when, and its streak of days, as
            // Discord's row.
            let mut when = row![].spacing(4).align_y(Alignment::Center);
            if entry.game {
                when = when.push(ctx.look.glyph(Icon::Gamepad, 12, inks.ink3));
            }
            when = when.push(
                text(format!("{music}{}", time_ago(at)))
                    .size(12)
                    .color(inks.ink3),
            );
            if let Some(days) = entry.streak {
                when = when.push(
                    text(format!("\u{26a1} {days}x Streak"))
                        .size(12)
                        .color(inks.ink3),
                );
            }
            lines = lines.push(when);
        }
        list = list.push(
            container(
                row![
                    showcase(
                        ctx,
                        shown,
                        entry.picture.as_deref(),
                        &entry.title,
                        60.0,
                        22.0,
                        inks
                    ),
                    lines
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(12)
            .height(84)
            .width(Length::Fill)
            .clip(true)
            .style(move |_| rounded(tile, 10)),
        );
    }
    list.into()
}

/// Their board's widgets, each with its games.
fn board_tab<'a>(ctx: crate::ctx::Ctx<'a>, shown: &'a Shown, inks: &Inks) -> Element<'a, Message> {
    let profile = shown.look.profile();
    if profile.board_asked && !profile.board_named {
        return note(inks.ink2, tr("Loading the board..."));
    }
    if profile.widgets.is_empty() {
        return note(inks.ink3, tr("Nothing on the board yet."));
    }
    board_cards(
        ctx,
        shown,
        inks,
        column![].spacing(12),
        &ctx.profiles.expanded_widgets,
        false,
    )
    .into()
}

/// A game's tag in sentence case, as Discord's pills: `looking_for_tips`
/// reads "Looking for tips".
pub(crate) fn game_tag(tag: &str) -> String {
    let words = tag.replace('_', " ");
    let mut letters = words.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// How Discord's client lays out a widget of games: Favorite Game and
/// Games in Rotation as cards, with what was said and the tags beside the
/// cover, Want to Play and Games I Like as a grid of covers. Each shows its
/// first `preview` games until expanded, and holds at most `most`.
struct BoardLayout {
    details: bool,
    preview: usize,
    most: usize,
}

fn board_layout(widget: &ProfileWidget) -> BoardLayout {
    let (details, preview, most) = match widget.title.as_str() {
        "Favorite Game" => (true, 1, 1),
        "Games in Rotation" => (true, 2, 5),
        _ => (false, 8, 20),
    };
    BoardLayout {
        details,
        preview,
        most,
    }
}

fn board_games(widget: &ProfileWidget, expanded: bool) -> &[ProfileGame] {
    if expanded {
        &widget.games
    } else {
        &widget.games[..widget.games.len().min(board_layout(widget).preview)]
    }
}

pub(super) fn board_picture_urls<'a>(
    widgets: &'a [ProfileWidget],
    expanded: &'a HashSet<usize>,
) -> impl Iterator<Item = String> + 'a {
    widgets.iter().enumerate().flat_map(|(index, widget)| {
        board_games(widget, expanded.contains(&index))
            .iter()
            .filter_map(|game| game.icon.clone())
    })
}

/// The board's widgets, each with its games, after what `list` holds.
fn board_cards<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
    mut list: Column<'a, Message>,
    expanded: &HashSet<usize>,
    in_editor: bool,
) -> Column<'a, Message> {
    let profile = shown.look.profile();
    let tile = inks.tile;
    for (index, widget) in profile.widgets.iter().enumerate() {
        let is_expanded = expanded.contains(&index);
        let visible = board_games(widget, is_expanded);
        let layout = board_layout(widget);
        let details = layout.details;
        let mut heading = column![
            text(widget.title.as_str())
                .size(13)
                .font(SEMIBOLD)
                .color(inks.ink)
                .wrapping(text::Wrapping::None)
        ]
        .spacing(2);
        // The client's subtitle while editing a widget that has games.
        if in_editor && widget.lists_games && !widget.games.is_empty() {
            let hint = if layout.most == 1 {
                tr("Choose 1 game").to_owned()
            } else {
                i18n::fill(tr("Add up to {} games"), &[&layout.most])
            };
            heading = heading.push(text(hint).size(12).color(inks.ink2));
        }
        let mut card = column![heading].spacing(10);
        if widget.lists_games && !details {
            let mut grid = row![].spacing(10);
            for game in visible {
                grid = grid.push(board_cover(ctx, shown, game, inks));
            }
            card = card.push(container(grid.wrap().vertical_spacing(10)).max_width(358));
        }
        for game in visible.iter().filter(|_| details) {
            let mut words = column![
                text(game.name.as_str())
                    .size(13)
                    .font(MEDIUM)
                    .color(inks.ink)
                    .wrapping(text::Wrapping::None)
            ]
            .spacing(2);
            if let Some(comment) = &game.comment {
                words = words.push(text(comment.as_str()).size(12).color(inks.ink2));
            }
            // How they play it, in Discord's words, as small pills in
            // sentence case.
            if !game.tags.is_empty() {
                let pill = inks.tile;
                let mut tags = row![].spacing(4);
                for tag in &game.tags {
                    tags = tags.push(
                        container(text(game_tag(tag)).size(11).color(inks.ink2))
                            .padding([2, 6])
                            .style(move |_| rounded(pill, 8)),
                    );
                }
                words = words.push(tags.wrap().vertical_spacing(4));
            }
            card = card.push(
                row![board_cover(ctx, shown, game, inks), words]
                    .spacing(10)
                    .align_y(Alignment::Center),
            );
        }
        if board_games(widget, false).len() < widget.games.len() {
            let event = if in_editor {
                Event::Editor(super::editor::Event::ToggleBoardWidget(index))
            } else {
                Event::ToggleBoardWidget(index)
            };
            card = card.push(super::editor::link_text(
                if is_expanded {
                    tr("Show less")
                } else {
                    tr("Show more")
                },
                inks.ink2,
                Message::Profile(event),
            ));
        }
        if !widget.lists_games {
            card = card.push(
                text(tr("This one only shows in Discord for now."))
                    .size(12)
                    .color(inks.ink3),
            );
        }
        list = list.push(
            container(card)
                .padding(14)
                .width(Length::Fill)
                .style(move |_| rounded(tile, 12)),
        );
    }
    list
}

fn board_cover<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &Shown,
    game: &'a ProfileGame,
    inks: &Inks,
) -> Element<'a, Message> {
    let size = Size::new(82.0, 110.0);
    let well = inks.field;
    let face: Element<'a, Message> = game
        .icon
        .as_deref()
        .and_then(|url| crate::profile::profile_picture(ctx, shown, url, 82, 110, true))
        .map(|picture| Pic::new(picture, size).radius(8.0).into())
        .unwrap_or_else(|| {
            container(
                text(game.name.as_str())
                    .size(12)
                    .font(MEDIUM)
                    .color(inks.ink2),
            )
            .padding(6)
            .center_x(size.width)
            .center_y(size.height)
            .clip(true)
            .style(move |_| rounded(well, 8))
            .into()
        });
    let theme = ctx.look.theme;
    let label = text(game.name.as_str())
        .size(13)
        .font(SEMIBOLD)
        .color(theme.token_colour("on-tooltip", theme.text));
    let mut details = column![label].spacing(3);
    if let Some(comment) = &game.comment {
        details = details.push(text(comment.as_str()).size(12).color(theme.muted));
    }
    if !game.tags.is_empty() {
        let tags = game
            .tags
            .iter()
            .map(|tag| game_tag(tag))
            .collect::<Vec<_>>();
        details = details.push(text(tags.join(" · ")).size(12).color(theme.muted));
    }
    tooltip(
        face,
        crate::controls::tip_wrap(
            theme,
            container(details)
                .max_width(230)
                .padding([6, 9])
                .style(crate::controls::tip_style(theme)),
        ),
        tooltip::Position::Top,
    )
    .into()
}

/// Their wishlist, three to a row.
fn wishlist_tab<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let mut list = column![].spacing(12);
    if !look.wishlist_note.is_empty() {
        list = list.push(note(inks.ink2, look.wishlist_note));
    }
    let items = match &profile.wishlist {
        Wishlist::Loaded(items) => items.as_slice(),
        _ => &[],
    };
    if look.wishlist_note.is_empty() && items.is_empty() {
        let words = if look.own {
            tr("Nothing on your wishlist yet.")
        } else {
            tr("Nothing on their wishlist.")
        };
        return list.push(note(inks.ink3, words)).into();
    }
    wishlist_cards(ctx, shown, items, inks, list).into()
}

/// The wishlist's items, three to a row, after what `list` holds.
fn wishlist_cards<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    items: &'a [yapfast_core::chat::WishlistItem],
    inks: &Inks,
    mut list: Column<'a, Message>,
) -> Column<'a, Message> {
    let tile = inks.tile;
    let card_width = 168.0;
    for chunk in items.chunks(3) {
        let mut cards = row![].spacing(12);
        for item in chunk {
            cards = cards.push(
                container(
                    column![
                        showcase(
                            ctx,
                            shown,
                            item.picture.as_deref(),
                            &item.name,
                            card_width - 20.0,
                            40.0,
                            inks
                        ),
                        text(item.name.as_str())
                            .size(12)
                            .font(MEDIUM)
                            .color(inks.ink)
                            .wrapping(text::Wrapping::None)
                            .width(Length::Fill)
                            .align_x(Alignment::Center),
                    ]
                    .spacing(8),
                )
                .padding(10)
                .width(card_width)
                .clip(true)
                .style(move |_| rounded(tile, 12)),
            );
        }
        list = list.push(cards);
    }
    list
}

/// What the profile editor's tabs show of the profile as it will be: the
/// widgets and the wishlist with what adding to them from here is, and
/// what's going on now. `board` is the board's note while the profile
/// loads or after it failed to.
pub(super) fn editor_tab_page<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    tab: Tab,
    inks: &Inks,
    board: Option<&'static str>,
    expanded: &HashSet<usize>,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let heading = |words: String| text(words).size(13).font(SEMIBOLD).color(inks.ink2);
    let soon = || {
        text(tr("Adding more from Gabbro is coming soon."))
            .size(12)
            .color(inks.ink3)
    };
    let page = match tab {
        Tab::Activity => {
            let mut list = column![heading(tr("Current activity").to_owned())].spacing(10);
            let voice = crate::profile::activity::voice_card(ctx, &profile.id, look.own, inks, false);
            if look.activities.is_empty() && voice.is_none() {
                list = list.push(note(inks.ink3, tr("Nothing going on right now.")));
            }
            if let Some(card) = voice {
                list = list.push(activity_tile(card, inks));
            }
            for activity in &look.activities {
                list = list.push(activity_tile(
                    crate::profile::activity::activity_card_view(
                        ctx, activity, inks, None, true, look.bot,
                    ),
                    inks,
                ));
            }
            list
        }
        Tab::Board => {
            let mut list = column![].spacing(12);
            match board {
                Some(words) => list = list.push(note(inks.ink2, words)),
                None => {
                    if profile.widgets.is_empty() {
                        list = list.push(note(inks.ink2, tr("Nothing on your board yet.")));
                    } else {
                        list = list.push(heading(tr("Your Widgets").to_owned()));
                    }
                    list = list.push(soon());
                }
            }
            board_cards(ctx, shown, inks, list, expanded, true)
        }
        Tab::Wishlist => {
            let items = match &profile.wishlist {
                Wishlist::Loaded(items) => items.as_slice(),
                _ => &[],
            };
            let mut list = column![].spacing(12);
            match items.len() {
                0 => {}
                count => list = list.push(heading(i18n::trn("{n} Item", "{n} Items", count))),
            }
            if !look.wishlist_note.is_empty() {
                list = list.push(note(inks.ink2, look.wishlist_note));
            } else if items.is_empty() {
                list = list.push(note(inks.ink2, tr("Nothing on your wishlist yet.")));
            }
            if look.wishlist_note.is_empty() || !items.is_empty() {
                list = list.push(soon());
            }
            wishlist_cards(ctx, shown, items, inks, list)
        }
        Tab::Friends | Tab::Servers => return tab_page(ctx, shown, tab, inks),
    };
    let page = if tab == Tab::Board {
        page.padding(Padding {
            right: 14.0,
            bottom: 6.0,
            ..Padding::ZERO
        })
    } else {
        page
    };
    scroll_view(page.width(Length::Fill))
        .height(Length::Fill)
        .style(scrollbar(ctx.look.theme))
        .into()
}

/// A picture on the Board, Wishlist or Activity tab; what has none
/// shows its name's first letter.
fn showcase<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    url: Option<&str>,
    name: &str,
    side: f32,
    initial: f32,
    inks: &Inks,
) -> Element<'a, Message> {
    let well = inks.tile;
    let picture = url.and_then(|url| {
        crate::profile::profile_picture(ctx, shown, url, side as u32, side as u32, false)
    });
    match picture {
        Some(picture) => Pic::square(picture, side).radius(8.0).into(),
        None => container(
            text(initials(name).chars().take(1).collect::<String>())
                .size(initial)
                .font(BOLD)
                .color(inks.ink3),
        )
        .center(side)
        .style(move |_| rounded(well, 8))
        .into(),
    }
}

/// A mutual friend's round face with their presence, or a server's
/// rounded square.
fn list_face<'a>(
    ctx: crate::ctx::Ctx<'a>,
    url: Option<&str>,
    name: &str,
    person: bool,
    presence: Option<Presence>,
    inks: &Inks,
) -> Element<'a, Message> {
    let face = ctx.avatar(url, name, 40.0, if person { 20.0 } else { 12.0 }, 1.0);
    let Some(dot) = presence
        .filter(|presence| *presence != Presence::Offline)
        .and_then(|presence| ctx.mark(Mark::Dot(presence, rgb(inks.ground))))
    else {
        return face;
    };
    stack![face, placed(Pic::square(dot, 20.0), 24.0, 24.0)]
        .width(44)
        .height(44)
        .into()
}

/// An activity's card on its tile, 12 px in, as the full profile's are.
fn activity_tile<'a>(card: Element<'a, Message>, inks: &Inks) -> Element<'a, Message> {
    let tile = inks.tile;
    container(card)
        .padding(12)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(tile.into()),
            border: iced::Border {
                radius: 8.0.into(),
                ..iced::Border::default()
            },
            ..Default::default()
        })
        .into()
}
