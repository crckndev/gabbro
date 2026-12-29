//! The account's card at the foot of the rail and the sidebar: the avatar
//! with its presence, the name and what the account is up to (its username
//! under the pointer), then the mic, the headphones and Settings.

use iced::{
    Alignment, Element, Length, Padding, Point,
    widget::{column, container, mouse_area, row, text},
};
use yapfast_core::{
    application::AppState,
    chat::{CustomStatus, Presence},
    i18n::tr,
    voice,
};

use crate::{
    app::{App, Message},
    fonts::{BOLD, MEDIUM},
    looks::{Status, one_line},
    people::StatusInk,
    pictures::{Face, Icon},
    paint,
    style::rounded,
    theme::rgb,
    widgets::{Pic, PlateRow},
};

/// The card's height and its inset from the window's edges.
pub const HEIGHT: f32 = 58.0;
pub const INSET: f32 = 8.0;
/// The avatar on the card.
const AVATAR: f32 = 32.0;
/// The button the picture and the name make, over their 32 px.
const ZONE: f32 = 42.0;

/// What the card shows of the account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    pub name: String,
    pub username: String,
    pub avatar: Option<String>,
    pub presence: Option<Presence>,
    pub status: Status,
    status_unicode_emoji: Option<&'static str>,
    /// In a call, and muted or deafened there; out of one, how calls are
    /// joined.
    pub in_call: bool,
    pub muted: bool,
    /// Discord won't let this account speak in the call's channel, so
    /// its mute shows on and does nothing.
    pub speaking_blocked: bool,
    pub deafened: bool,
    /// The call's voice is through, so its mute and deafen act; while it
    /// joins or leaves they wait.
    pub ready: bool,
    /// The microphone carries voice in the call.
    pub speaking: bool,
    /// Discord is linked, so the avatar and the name open the status's
    /// popover.
    pub linked: bool,
    /// The dot shown without a Discord presence: the preview's, or whether
    /// the account syncs.
    pub dot: Dot,
}

/// What the dot on an account with no Discord presence says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dot {
    #[default]
    Preview,
    Online,
    Offline,
}

impl Account {
    fn avatar_message(&self) -> Option<Message> {
        let url = self.avatar.as_ref().filter(|url| !url.is_empty())?;
        Some(Message::Image(crate::image_viewer::Event::OpenAvatar(
            self.name.clone(),
            url.clone(),
        )))
    }

    pub fn viewable_avatar<'a>(
        &self,
        face: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let face = face.into();
        match self.avatar_message() {
            Some(message) => mouse_area(face)
                .on_press(message)
                .interaction(iced::mouse::Interaction::Pointer)
                .into(),
            None => face,
        }
    }

    /// Shown muted: in a call, as it is; out of one, as calls are joined.
    fn shown_muted(&self, join: (bool, bool)) -> bool {
        if self.in_call {
            self.muted || self.speaking_blocked
        } else {
            !join.0 || join.1
        }
    }

    fn shown_deafened(&self, join: (bool, bool)) -> bool {
        if self.in_call { self.deafened } else { join.1 }
    }
}

/// What a custom status says, and its custom emoji's picture.
fn custom_words(status: &CustomStatus) -> (String, Option<String>) {
    let text = status.text.trim();
    match (&status.emoji, &status.emoji_id) {
        (_, Some(id)) => (one_line(text), yapfast_core::discord::emoji_picture(id)),
        (Some(emoji), None) if text.is_empty() => (emoji.clone(), None),
        (Some(emoji), None) => (one_line(&format!("{emoji} {text}")), None),
        (None, None) => (one_line(text), None),
    }
}

/// The card, from the core's state.
pub fn account(state: &AppState) -> Account {
    // The profile's name, else the account's id with a Matrix id's server
    // left off.
    let id = state.account.as_deref().unwrap_or(tr("Preview"));
    let name = state.account_name.as_deref().unwrap_or_else(|| {
        id.strip_prefix('@')
            .and_then(|rest| rest.split_once(':'))
            .map_or(id, |(local, _)| local)
    });
    let live = state.online && !state.preview;
    let custom_status = state.custom_status.as_ref().filter(|_| live);
    let custom = custom_status.map(custom_words);
    // The game shown as playing: alone it names the game, before a custom
    // status it adds a bullet.
    let playing = state
        .discord_playing
        .as_ref()
        .filter(|_| live && state.discord_show_game);
    // What this account shares, as Discord's panel writes it: the first
    // activity's icon and words, or its icon, a bullet and the custom
    // status.
    // In a call it's that, with the custom status after it if there's one.
    let calling = state
        .voice
        .room
        .as_deref()
        .filter(|_| live && state.voice.active())
        .is_some_and(|room| {
            yapfast_core::discord::parse_room(room)
                .is_some_and(|(guild, _)| guild != yapfast_core::discord::DM_GUILD)
        });
    let in_call = calling.then(|| {
        Status::voice(
            state.voice.sharing.is_some(),
            custom.as_ref().map(|(words, _)| words.as_str()),
        )
    });
    let shared = in_call.or_else(|| (live && !state.discord_activities.is_empty()).then(|| {
        crate::looks::Status::activity(
            &state.discord_activities,
            custom.as_ref().map(|(words, _)| words.as_str()),
        )
    }));
    let words = if state.preview {
        tr("Local only").to_owned()
    } else if let Some(shared) = shared.as_ref().filter(|shared| !shared.bullet) {
        shared.words.clone()
    } else if let Some((words, _)) = &custom {
        words.clone()
    } else if let Some(playing) = playing {
        playing.name.clone()
    } else if live
        && state.discord_online
        && let Some(status) = state.discord_presence
    {
        tr(crate::status::presence_label(status)).to_owned()
    } else if let Some(status) = &state.account_status {
        status.clone()
    } else if state.online {
        tr("Online").to_owned()
    } else {
        tr("Offline, sync paused").to_owned()
    };
    let presence = if cfg!(feature = "matrix") || state.preview {
        None
    } else if !state.discord_online {
        Some(Presence::Offline)
    } else {
        Some(state.discord_presence.unwrap_or_default().indicator())
    };
    Account {
        name: name.to_owned(),
        username: state.account_username.clone().unwrap_or_default(),
        avatar: state.account_avatar.clone(),
        presence,
        status_unicode_emoji: custom_status
            .filter(|status| status.emoji_id.is_none())
            .filter(|_| shared.as_ref().is_none_or(|activity| activity.bullet))
            .and_then(|status| status.emoji.as_deref())
            .and_then(emojis::get)
            .map(emojis::Emoji::as_str),
        status: match &shared {
            Some(shared) => Status {
                words,
                emoji: if shared.bullet {
                    custom.and_then(|(_, emoji)| emoji)
                } else {
                    None
                },
                icon: shared.icon,
                bullet: shared.bullet,
                more: shared.more,
            },
            None => Status {
                words,
                emoji: custom.and_then(|(_, emoji)| emoji),
                icon: u8::from(playing.is_some()),
                bullet: playing.is_some() && state.custom_status.is_some(),
                more: 0,
            },
        },
        in_call: state.voice.active(),
        muted: state.voice.muted,
        speaking_blocked: state.voice.speaking_blocked(),
        deafened: state.voice.deafened,
        ready: matches!(
            state.voice.phase,
            voice::Phase::Connected | voice::Phase::Reconnecting
        ),
        // As the account's own tile in the call rings.
        speaking: state.voice.active()
            && state
                .voice
                .participants
                .iter()
                .any(|person| person.local && crate::call::speaking(person)),
        linked: state.discord_linked || state.servers.iter().any(|server| server.discord),
        dot: if state.preview {
            Dot::Preview
        } else if state.online {
            Dot::Online
        } else {
            Dot::Offline
        },
    }
}

/// What's done on the card.
#[derive(Clone, Debug)]
pub enum Event {
    Point(bool),
    Mute,
    Deafen,
    /// Offline: connect again now, not when the backend next tries.
    Reconnect,
    /// This account's profile in the server that's open.
    Profile,
    /// The game being played shows on the account, or stops.
    Game,
}

pub fn update(app: &mut App, event: Event) -> iced::Task<Message> {
    match event {
        Event::Profile => {
            let Some(user) = app.client.state().discord_user.clone() else {
                return iced::Task::none();
            };
            let at = app.pressed.get();
            return app.open_card(user, at);
        }
        Event::Game => {
            let shown = app.client.state().discord_show_game;
            app.client
                .dispatch(yapfast_core::application::Action::ShowGame(!shown));
        }
        Event::Point(pointed) => {
            app.account_pointed = pointed;
            return app.ask();
        }
        // In a call they toggle once its voice is through; out of one
        // they say how the next starts.
        Event::Mute | Event::Deafen if app.account.in_call && !app.account.ready => {
            return iced::Task::none();
        }
        Event::Mute if app.account.in_call => {
            app.client
                .dispatch(yapfast_core::application::Action::Voice(
                    voice::Command::Mute(!app.account.muted),
                ));
        }
        Event::Deafen if app.account.in_call => {
            app.client
                .dispatch(yapfast_core::application::Action::Voice(
                    voice::Command::Deafen(!app.account.deafened),
                ));
        }
        Event::Mute | Event::Deafen => {
            crate::call::toggle_on_join(app, matches!(event, Event::Deafen));
            return iced::Task::none();
        }
        Event::Reconnect if app.client.state().busy => return iced::Task::none(),
        Event::Reconnect => app
            .client
            .dispatch(yapfast_core::application::Action::RetrySync),
    }
    app.sync()
}

fn account_ground(theme: &crate::theme::Theme) -> iced::Color {
    use crate::theme::{contrast, mix};
    // Discord's card is told from what's round it by its outline alone.
    let colour = if theme.bonfire || contrast(theme.panel, theme.rail) >= 1.12 {
        theme.panel
    } else if theme.dark {
        theme.raised
    } else {
        mix(theme.raised, iced::Color::WHITE, 0.5)
    };
    theme.token_colour("account", colour)
}

/// The card, inset from the rail's and the sidebar's edges: the avatar,
/// the name over its status line, then the mic, the headphones and
/// Settings. As Discord's, the buttons keep their carets at every width
/// and the name is cut with "…" to what they leave.
pub fn view<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    view_under(ctx, None)
}

/// The card under the call's panel `over` it, both in one box, as Discord
/// has them in a call.
pub fn view_under<'a>(
    ctx: crate::ctx::Ctx<'a>,
    over: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let corners = if over.is_some() {
        [0.0, 0.0, 8.0, 8.0]
    } else {
        [8.0; 4]
    };
    let ground = account_ground(theme);
    let account = ctx.account;
    let pointed = ctx.account_pointed;
    let state = ctx.state;
    let decoration = state
        .cosmetics
        .decoration(state.account_decoration.as_deref());
    let face = ctx.face(
        Face::new(account.avatar.as_deref(), &account.name, AVATAR)
            .decoration(decoration, pointed)
            .dot(
                account
                    .presence
                    .map(|presence| (presence, rgb(ground), Point::new(19.0, 19.0))),
            ),
    );
    let face = ring_and_dot(ctx, account, face, ground);
    // A theme may leave the account's own avatar out.
    let hide_avatar =
        crate::theme_chrome::hides(ctx, yapfast_core::themes::chrome::Hide::AccountAvatar);
    let face: Element<'a, Message> = if hide_avatar {
        iced::widget::Space::new().width(0).into()
    } else {
        face
    };
    let face = crate::theme_effects::slot(
        face,
        ctx,
        yapfast_core::themes::package::Slot::OwnAvatar,
        Some(ground),
    );
    // Discord's `--text-subtle`.
    let subtle = if theme.bonfire {
        theme.ink(0xabacb2, 0x96979e)
    } else {
        theme.muted
    };
    let second: Element<'a, Message> = if pointed && !account.username.is_empty() {
        // The username is personal information to streamer mode, as
        // Discord's panel hides it; the name shown stays.
        ctx.cover(
            crate::privacy::Detail::Usernames,
            text(account.username.as_str())
                .size(theme.type_size("small", 12.0))
                .line_height(iced::Pixels(13.0))
                .font(theme.font("small", MEDIUM))
                .color(subtle)
                .wrapping(text::Wrapping::None),
        )
    } else {
        let mut ink = StatusInk::under_name(ctx.look.theme, 1.0);
        ink.ink = subtle;
        let painted = account.status_unicode_emoji.and_then(|emoji| {
            let picture = ctx.emoji_picture(emoji, ink.emoji_side() as u32)?;
            // The status starts with the selected emoji, then a space if it has text.
            let words = account
                .status
                .words
                .split_once(' ')
                .map_or("", |(_, words)| words);
            Some((picture, words))
        });
        ctx.cover(
            crate::privacy::Detail::Statuses,
            ctx.status_line_with_emoji(&account.status, ink, painted),
        )
    };
    let open = Message::Status(crate::status::Event::Toggle);
    // As Discord's panel: 16 px medium on an 18 px line, 2 px over the
    // 13 px line under it, cut with "…" where the card is narrow. Streamer
    // mode covers it with the display names.
    let names: Element<'a, Message> = column![
        container(ctx.cover_name(
            account.name.as_str(),
            Some(account.username.as_str()),
            crate::elide::elide(account.name.as_str())
                .size(16.0)
                .line_height(18.0)
                .font(if theme.packaged() {
                    theme.font("body", BOLD)
                } else {
                    MEDIUM
                })
                .color(theme.strong()),
        ))
        .height(18),
        container(second).height(16).align_y(Alignment::Center),
    ]
    .spacing(0.5)
    .width(Length::Fill)
    .into();
    // A plugin that replaces the account's name draws in its place; the
    // picture, the status menu and the call buttons stay Gabbro's.
    #[cfg(feature = "plugins")]
    let names = crate::plugin_slots::replaced(
        ctx,
        yapfast_core::plugins::slots::Slot::AccountIdentity,
        state.account.as_deref().unwrap_or_default(),
        false,
    )
    .unwrap_or(names);
    // The picture and the name are one button, lit as one.
    let own = ctx.layout.extras.on(crate::extras::ACCOUNT_PROFILE);
    let face: Element<'a, Message> = match account.avatar_message().filter(|_| !hide_avatar && !own) {
        Some(view) => mouse_area(face).on_right_press(view).into(),
        None => face,
    };
    let lit = theme.grey(0x33, 0x29);
    let zone = iced::widget::button(
        row![
            container(face).height(32),
            container(names)
                .height(ZONE)
                .width(Length::Fill)
                .padding(Padding::ZERO.top(4))
                .clip(true),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(Padding {
        left: 4.0,
        right: 4.0,
        ..Padding::ZERO
    })
    .height(ZONE)
    .width(Length::Fill)
    .on_press(open)
    .style(move |_, status| iced::widget::button::Style {
        background: crate::controls::lights(status).then(|| lit.into()),
        border: crate::style::round(4),
        ..Default::default()
    });
    let join = (
        ctx.layout.unmute_on_join.unwrap_or(true),
        ctx.layout.deafen_on_join,
    );
    let (mic, mic_label) = if account.speaking_blocked {
        (Icon::MicOff, tr("Suppressed"))
    } else if account.shown_muted(join) {
        (
            Icon::MicOff,
            tr("Unmute"),
        )
    } else {
        (
            Icon::Mic,
            tr("Mute"),
        )
    };
    let (ear, ear_label) = if account.shown_deafened(join) {
        (
            Icon::HeadphoneOff,
            tr("Undeafen"),
        )
    } else {
        (
            Icon::Headphones,
            tr("Deafen"),
        )
    };
    // Discord's pair: the device's toggle, 32 px, and 1 px on the 16 px caret
    // of its menu, which opens above it. Both light with the pointer on
    // either, and stay red while it's off.
    let (idle, muted) = if theme.bonfire {
        (subtle, crate::style::hex(paint::DND))
    } else {
        (theme.text, theme.danger)
    };
    // On a nameplate the icons are Discord's nine tenths of white, and their
    // carets as ever.
    let plate = crate::members::account_plate(ctx, HEIGHT, corners, pointed);
    let bright = if plate.is_some() && theme.bonfire {
        crate::style::hex(0xf1_eef0)
    } else {
        idle
    };
    let half = |face: Element<'a, Message>, width: f32, on: bool, label, message| {
        let red = |alpha: f32| iced::Color {
            a: alpha,
            ..crate::style::hex(0xd22d39)
        };
        let (rest, lit) = if on {
            (red(0.12), red(0.24))
        } else {
            (iced::Color::TRANSPARENT, theme.grey(0x33, 0x29))
        };
        let round = if width > 16.0 {
            [8.0, 0.0, 0.0, 8.0]
        } else {
            [0.0, 8.0, 8.0, 0.0]
        };
        let enabled = Option::is_some(&message);
        let face = iced::widget::button(container(face).center(Length::Fill))
            .padding(0)
            .width(width)
            .height(32)
            .on_press_maybe(message)
            .style(move |_, status| iced::widget::button::Style {
                background: Some(
                    if enabled && crate::controls::lights(status) {
                        lit
                    } else {
                        rest
                    }
                    .into(),
                ),
                border: iced::Border::default().rounded(crate::style::corners(round)),
                ..Default::default()
            });
        let tip = crate::controls::tip(theme, label);
        iced::widget::tooltip(face, tip, iced::widget::tooltip::Position::Top).gap(6)
    };
    let toggles = !account.in_call || account.ready;
    let pair = |icon, label: &'static str, on: bool, event, popup, options| -> Element<'a, Message> {
        let ink = if on { muted } else { idle };
        let face_ink = if on { muted } else { bright };
        let blocked = matches!(event, Event::Mute) && account.speaking_blocked;
        let message = (toggles && !blocked).then_some(Message::Account(event));
        // In a call, a gel theme's mute and deafen are gel buttons: the
        // danger gel while on.
        let gel = account
            .in_call
            .then(|| {
                crate::theme_art::gel_call_button(
                    ctx,
                    icon,
                    18,
                    label,
                    if on {
                        crate::theme_art::GelTone::Danger
                    } else {
                        crate::theme_art::GelTone::Plain
                    },
                    (30.0, 30.0),
                    message.clone(),
                )
            })
            .flatten();
        let device = gel.unwrap_or_else(|| {
            let face = ctx.look.device_glyph(icon, 20, face_ink, false);
            half(face, 32.0, on, label, message).into()
        });
        let caret = half(
            ctx.look.glyph(Icon::ChevronDown, 16, ink).into(),
            16.0,
            on,
            options,
            Some(Message::Call(crate::call::Event::Open(popup))),
        );
        let pair = row![ctx.popup_on_right_click(device, popup), ctx.spot(caret)].spacing(1);
        if on {
            return pair.into();
        }
        let wash = theme.grey(0x14, 0x14);
        let ground = container(iced::widget::Space::new().width(49).height(32))
            .style(move |_| rounded(wash, 8));
        crate::widgets::Hover::new(pair, ground).into()
    };
    let controls = row![
        pair(
            mic,
            mic_label,
            account.shown_muted(join) || account.speaking_blocked,
            Event::Mute,
            crate::call::Popup::Input,
            tr("Input Options"),
        ),
        pair(
            ear,
            ear_label,
            account.shown_deafened(join),
            Event::Deafen,
            crate::call::Popup::Output,
            tr("Output Options"),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    // Offline, Reconnect before Settings.
    let state = ctx.state;
    let controls = if ctx.layout.extras.on(crate::extras::ACTIVITY_TOGGLE)
        && state.discord_user.is_some()
    {
        let shown = state.discord_show_game;
        controls.push(tinted_button(
            ctx,
            Icon::Gamepad,
            if shown {
                tr("Stop showing your game")
            } else {
                tr("Show the game you're playing")
            },
            if shown { bright } else { theme.danger_text },
            20,
            Some(Message::Account(Event::Game)),
        ))
    } else {
        controls
    };
    let controls = if !state.preview && !state.online {
        controls.push(tinted_button(
            ctx,
            Icon::Refresh,
            tr("Reconnect"),
            theme.secondary,
            20,
            (!state.busy).then_some(Message::Account(Event::Reconnect)),
        ))
    } else {
        controls
    };
    let controls = controls.push(tinted_button(
        ctx,
        Icon::Settings,
        tr("User Settings"),
        bright,
        20,
        Some(crate::app::settings(crate::settings::Event::Reopen)),
    ));
    let extras = &ctx.layout.extras;
    let zone: Element<'a, Message> = if extras.on(crate::extras::ACCOUNT_PROFILE)
        && state.discord_user.is_some()
    {
        mouse_area(zone)
            .on_right_press(Message::Account(Event::Profile))
            .into()
    } else {
        zone.into()
    };
    let card = row![zone];
    // Streamer mode's pill, while it's on (`privacy_notice`).
    let card = match crate::privacy_notice::pill(ctx) {
        Some(pill) => card.push(pill),
        None => card,
    }
    .push(controls)
    .spacing(8)
    .padding(Padding {
        left: 8.0,
        right: 13.0,
        ..Padding::ZERO
    })
    .height(HEIGHT)
    .align_y(Alignment::Center);
    // The username shows with the pointer anywhere on the card.
    let card = mouse_area(card)
        .on_enter(Message::Account(Event::Point(true)))
        .on_exit(Message::Account(Event::Point(false)));
    // The account's nameplate fills the card, playing under the pointer.
    let card: Element<'a, Message> =
        match plate {
            Some((plate, palette)) => PlateRow::new(card, Some(plate), palette, ground, 0.0, 1.0)
                .corners(corners)
                .account()
                .into(),
            None => card.into(),
        };
    // A theme's glass account card floats as a pane of its own (see
    // `app::view`): the glass is its ground and edge, as in Slint, so the
    // card is bare and fills it.
    if ctx
        .themes
        .glass(
            &theme.id,
            yapfast_core::themes::package::art::ArtSurface::Account,
        )
        .is_some()
    {
        return card;
    }
    // Discord's `--border-muted` round the card.
    let edge = if theme.bonfire {
        theme.ink(0x252529, 0x18181a)
    } else {
        iced::Color::TRANSPARENT
    };
    let card: Element<'a, Message> = match over {
        Some(over) => iced::widget::column![
            over,
            crate::controls::bar(edge, Length::Fill, 1),
            card
        ]
        .into(),
        None => card,
    };
    container(
        container(card)
            .clip(true)
            .style(move |_| iced::widget::container::Style {
                border: iced::Border {
                    color: edge,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..rounded(ground, 8)
            }),
    )
    .padding(Padding {
        left: INSET,
        right: INSET,
        bottom: INSET,
        top: 0.0,
    })
    .into()
}

/// The avatar in the green ring while the microphone carries voice, and,
/// with no Discord presence to show, a dot saying whether the account
/// syncs: the accent in the preview, green online, grey offline. The ring
/// goes under the avatar, so the presence dot and its cutout sit over it,
/// as in Discord.
fn ring_and_dot<'a>(
    ctx: crate::ctx::Ctx<'a>,
    account: &Account,
    face: Element<'a, Message>,
    ground: iced::Color,
) -> Element<'a, Message> {
    use iced::widget::{Space, pin, stack};
    let theme = ctx.look.theme;
    let mut layers = stack![face];
    if account.speaking {
        let ring = theme.live;
        let side = AVATAR + 6.0;
        layers = layers.push_under(crate::widgets::Overhang::new(
            container(Space::new())
                .width(side)
                .height(side)
                .style(move |_| iced::widget::container::Style {
                    border: iced::Border {
                        color: ring,
                        width: 2.0,
                        radius: (side / 2.0).into(),
                    },
                    ..Default::default()
                }),
            -3.0,
            -3.0,
        ));
    }
    if account.presence.is_none() {
        let ink = match account.dot {
            Dot::Preview => theme.accent,
            Dot::Online => theme.live,
            Dot::Offline => theme.faint,
        };
        let dot = container(
            container(Space::new())
                .width(8)
                .height(8)
                .style(move |_| rounded(ink, 4)),
        )
        .width(14)
        .height(14)
        .center(14)
        .style(move |_| rounded(ground, 7));
        // A pixel past the avatar's corner.
        layers = layers.push(pin(dot).x(AVATAR - 13.0).y(AVATAR - 13.0));
    }
    layers.width(AVATAR).height(AVATAR).into()
}

/// An icon button of the card's, 32 px, its glyph in `ink`; greyed
/// without a message.
fn tinted_button<'a>(
    ctx: crate::ctx::Ctx<'a>,
    icon: Icon,
    label: &'static str,
    ink: iced::Color,
    glyph: u32,
    message: Option<Message>,
) -> Element<'a, Message> {
    let face = Pic::square(ctx.look.icon(icon, glyph, rgb(ink)), glyph as f32);
    let lit = ctx.look.theme.grey(0x33, 0x29);
    ctx.look
        .face_button(face, 32.0, label, message)
        .radius(8.0)
        .hover_wash(lit)
        .into()
}
