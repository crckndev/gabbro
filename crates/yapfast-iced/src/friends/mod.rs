//! The Discord friends list and the requests screen, in place of a
//! conversation on the DM home: the header's Online and All tabs and Add
//! Friend; the friends with their presence, voice channel and status, a
//! message button and their menu; friend and message requests with their
//! answers, those sent, and spam folded away; and the dialog that adds a
//! friend by username.

use crate::widgets::scroll_view;
use iced::{
    Alignment, Element, Length, Padding, Point, Task,
    widget::{Space, button, column, container, mouse_area, operation, row, stack, text},
};
use yapfast_core::{
    application::{Action, AddFriend, DmScreen, Navigation},
    chat::{Blocked, Friend, Presence, RelationshipChange},
    i18n::{self, tr},
};

use crate::{
    app::{App, Message},
    controls::{self, Kind, action, field, lit_style},
    dialog::dialog,
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    looks::Status,
    people::StatusInk,
    people::{Person, Spot, voice_spots},
    pictures::{Face, Icon},
    style::{rounded, thick_scrollbar},
    sync::Scroll,
    theme::rgb,
    widgets::{RightPress, Rows},
};

pub mod requests;

use requests::request_rows;
pub use requests::waiting;

/// A friend's row, and the list's room above its first.
const ROW: f32 = 62.0;
/// The search field's and the add dialog's field's ids.
pub const SEARCH: &str = "friend-search";
pub const ADD_FIELD: &str = "add-friend";
/// The add dialog's width.
const ADD_WIDTH: f32 = 460.0;
/// The friends list's id, which a switch of tab scrolls back to its top.
const LIST: &str = "friends";

/// Which tab of the friends screen is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Online,
    All,
    Blocked,
}

/// What the friends and requests screens keep.
#[derive(Default)]
pub struct Friends {
    /// Which tab of the friends screen is selected.
    pub tab: Tab,
    pub filter: String,
    pub scroll: Option<Scroll>,
    pub discover_scroll: Option<Scroll>,
    pub discover_pictures: std::collections::HashSet<String>,
    pub spam_open: bool,
    /// The add dialog's username, and whether its last request went.
    pub add_name: String,
    add_sent: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Tab(Tab),
    Filter(String),
    Scrolled(Scroll),
    /// Their DM, from the row or its button.
    Message(String),
    /// Their menu, by a right click on their row.
    Menu(String),
    /// Their full profile, from a click on their avatar or name in Requests.
    Profile(String),
    /// Unblock someone from the Blocked tab.
    Unblock(String),
    Accept(String),
    Remove(String),
    /// A message request's conversation.
    Open(String),
    Spam,
    OpenAdd,
    /// Discord's note over the list was closed.
    DismissNote,
    /// Its link: the settings, where the blocked and ignored are.
    Settings,
    AddName(String),
    /// The links that add this account as a friend: one more, or all ended.
    Codes(yapfast_core::chat::FriendCodesAsk),
    /// One of them, copied.
    CopyCode(String),
    Send,
    CloseAdd,
}

/// The DM home's screen in place of a conversation, if one shows.
pub fn dm_screen(app: &App) -> Option<DmScreen> {
    let state = app.client.state();
    (state.navigation == Navigation::DirectMessages && state.selected.is_none())
        .then_some(state.dm_screen)
        .flatten()
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Tab(tab) => {
            // A tab shows its list in place of the Add Friend page.
            if app.client.state().add_friend.is_some() {
                app.client.dispatch(Action::CloseAddFriend);
            }
            app.friends.tab = tab;
            app.friends.scroll = None;
            return Task::batch([
                operation::scroll_to(
                    LIST,
                    iced::widget::scrollable::AbsoluteOffset {
                        x: None,
                        y: Some(0.0),
                    },
                ),
                app.ask(),
            ]);
        }
        Event::Filter(filter) => {
            app.friends.filter = filter;
            return app.ask();
        }
        Event::Scrolled(scroll) => {
            app.friends.scroll = Some(scroll);
            return app.ask();
        }
        Event::Message(user) => app.client.dispatch(Action::MessagePerson(user)),
        Event::Menu(user) => {
            let at = app.pressed.get();
            return crate::person_menu::open_person_menu(
                app,
                &user,
                at,
                crate::person_menu::CONTEXT_MENU,
            );
        }
        // Discord opens the full profile here, not the card.
        Event::Profile(user) => app
            .client
            .dispatch(Action::ShowProfile { user, large: true }),
        Event::Unblock(user) => app.client.dispatch(Action::ChangeRelationship {
            user,
            change: RelationshipChange::Unblock,
            location: "Friends",
        }),
        Event::Accept(user) => app.client.dispatch(Action::Befriend(user)),
        Event::Remove(user) => app.client.dispatch(Action::RemoveFriendRequest(user)),
        Event::Open(room) => {
            return app.update(Message::Side(crate::sidebar::Event::Select(room)));
        }
        Event::Spam => {
            app.friends.spam_open = !app.friends.spam_open;
            return app.ask();
        }
        Event::OpenAdd => {
            app.client.dispatch(Action::OpenAddFriend);
            app.friends.add_name.clear();
            app.friends.add_sent = false;
            return Task::batch([app.sync(), operation::focus(ADD_FIELD)]);
        }
        Event::DismissNote => {
            if let Some(user) = &app.client.state().discord_user {
                app.layout.blocked_notice_closed.insert(user.clone());
                crate::layout::store(
                    app.client.root(),
                    "blocked_notice_closed",
                    &app.layout.blocked_notice_closed,
                );
            }
        }
        Event::Settings => {
            return app.update(crate::app::settings(crate::settings::Event::Open(
                crate::settings::Section::Discord,
            )));
        }
        Event::AddName(name) => {
            app.friends.add_name = name;
            return Task::none();
        }
        Event::Codes(ask) => app
            .client
            .dispatch(yapfast_core::application::Action::FriendCodes(ask)),
        Event::CopyCode(code) => {
            return iced::clipboard::write(format!("https://discord.gg/{code}"));
        }
        Event::Send => {
            let name = app.friends.add_name.clone();
            if !name.trim().is_empty() {
                app.client.dispatch(Action::AddFriend(name));
            }
        }
        Event::CloseAdd => {
            app.client.dispatch(Action::CloseAddFriend);
            return Task::batch([app.sync(), crate::composer::refocus(app)]);
        }
    }
    app.sync()
}

/// A request that went clears the name, ready for the next.
pub fn friends_sync(app: &mut App) {
    let sent = app
        .client
        .state()
        .add_friend
        .as_ref()
        .is_some_and(|dialog| matches!(dialog.outcome, Some(Ok(_))));
    if sent && !app.friends.add_sent {
        app.friends.add_name.clear();
    }
    app.friends.add_sent = sent;
}

/// The pictures the friends and requests screens show: the avatars of
/// the friends in view, the requests', and Active Now's.
pub fn friends_pictures(app: &App) -> Vec<String> {
    let mut urls = Vec::new();
    match dm_screen(app) {
        Some(DmScreen::Friends) => {
            let scroll = app.friends.scroll.unwrap_or(Scroll::new(app.window.height));
            if app.friends.tab == Tab::Blocked {
                let shown = blocked_shown(app.ctx());
                let (first, last) = scroll.range(shown.len(), ROW, 0.0);
                for person in &shown[first..last] {
                    urls.extend(person.avatar.clone());
                }
            } else {
                let shown = friends_shown(app.ctx());
                let (first, last) = scroll.range(shown.len(), ROW, 0.0);
                let cosmetics = app.client.state().cosmetics;
                for friend in &shown[first..last] {
                    urls.extend(friend.avatar.clone());
                    // The decoration's still, and the animated one it plays
                    // while the friend is pointed at.
                    if let Some(still) = cosmetics.decoration(friend.decoration.as_deref()) {
                        urls.push(crate::looks::animated_url(still));
                        urls.push(still.to_owned());
                    }
                }
            }
            urls.extend(crate::active_now::active_now_pictures(app));
        }
        Some(DmScreen::Requests) => {
            let rows = request_rows(app.client.state(), false);
            for request in rows.incoming.iter().chain(&rows.sent).chain(&rows.spam) {
                urls.extend(request.avatar.map(str::to_owned));
            }
        }
        Some(DmScreen::Discover) => {
            urls.extend(crate::discover::pictures(app.ctx()).map(str::to_owned));
        }
        None => {}
    }
    urls
}

/// A friend counts as around unless offline.
fn around(friend: &Friend) -> bool {
    friend
        .presence
        .is_some_and(|presence| presence != Presence::Offline)
}

/// A presence in words, as the friends list says it.
fn presence_word(presence: Presence) -> &'static str {
    match presence {
        Presence::DoNotDisturb => tr("Do Not Disturb"),
        Presence::Idle => tr("Idle"),
        Presence::Online | Presence::Mobile => tr("Online"),
        _ => tr("Offline"),
    }
}

/// Whether Discord's Add Friend page takes the friends list's place.
pub fn add_page(ctx: crate::ctx::Ctx<'_>) -> bool {
    let state = ctx.state;
    state.add_friend.is_some()
        && state.navigation == Navigation::DirectMessages
        && state.selected.is_none()
        && state.dm_screen == Some(DmScreen::Friends)
}

/// The header over the friends list or the requests: the screen's icon
/// and name, and on the friends list its tabs, Add Friend and the button
/// for a new group DM.
pub fn friends_header<'a>(ctx: crate::ctx::Ctx<'a>, screen: DmScreen) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let (icon, name) = match screen {
        DmScreen::Friends => (Icon::Friends, tr("Friends")),
        DmScreen::Requests => (Icon::Envelope, tr("Message Requests")),
        DmScreen::Discover => (Icon::Compass, tr("Discover")),
    };
    let mut head = row![
        ctx.look.glyph(icon, 20, theme.channel_read).boxed(32.0),
        text(name)
            .size(16)
            .font(MEDIUM)
            .color(theme.channel_white),
        Space::new().width(8),
    ]
    .align_y(Alignment::Center);
    if screen == DmScreen::Friends {
        let tab = ctx.friends.tab;
        let page = add_page(ctx);
        let waiting = controls::count_badge(requests::incoming(ctx.state) as u64);
        let apart = || Space::new().width(16);
        head = head
            .push(crate::header::dot(theme))
            .push(Space::new().width(8))
            .push(header_tab(
                ctx,
                tr("Online"),
                tab == Tab::Online && !page,
                "",
                Some(Message::Friends(Event::Tab(Tab::Online))),
            ))
            .push(apart())
            .push(header_tab(
                ctx,
                tr("All"),
                tab == Tab::All && !page,
                "",
                Some(Message::Friends(Event::Tab(Tab::All))),
            ))
            .push(apart())
            .push(header_tab(
                ctx,
                tr("Pending"),
                false,
                &waiting,
                Some(Message::Side(crate::sidebar::Event::Requests)),
            ))
            .push(apart());
        // Only blocked accounts bring their tab, which Discord keeps in its
        // settings.
        if tab == Tab::Blocked {
            head = head
                .push(header_tab(
                    ctx,
                    tr("Blocked"),
                    !page,
                    "",
                    Some(Message::Friends(Event::Tab(Tab::Blocked))),
                ))
                .push(apart());
        }
        let (rest, lit, ink) = if page {
            // Discord's page open: the accent's words on a wash of it.
            let wash = crate::style::faded(theme.accent, 0.12);
            (wash, wash, theme.ink(0x8ea1ff, 0x6374f4))
        } else {
            (theme.accent, theme.accent_hover, theme.on_accent)
        };
        head = head.push(
            button(
                container(text(tr("Add Friend")).size(16).font(MEDIUM).color(ink))
                    .padding([0, 12])
                    .height(32)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .on_press_maybe((!page).then_some(Message::Friends(Event::OpenAdd)))
            .style(lit_style(Some(rest), lit, 8.0)),
        );
        head = head.push(Space::new().width(Length::Fill));
        // Discord's header ends with the button for a new group DM, which
        // opens the same chooser as a new message.
        if !ctx.state.preview {
            head = head.push(
                ctx.look
                    .icon_button(
                        Icon::MessageCirclePlus,
                        tr("New Group DM"),
                        Message::Switcher(crate::switcher::Event::OpenNewDm),
                    )
                    .size(32.0, 20)
                    .ink(theme.nav_read)
                    .below(),
            );
        }
    } else {
        head = head.push(Space::new().width(Length::Fill));
    }
    // With Discord's bar off, its Inbox and Help, as every header ends.
    head = head.extend(crate::header::bar_tools(ctx));
    container(head)
        // A pixel down, under the window's own line.
        .padding(Padding::ZERO.left(16).right(16).top(1))
        .width(Length::Fill)
        .height(crate::header::HEIGHT)
        .align_y(Alignment::Center)
        .into()
}

/// A tab in the friends header: 32 px tall, the chosen one on Discord's
/// selected ground, with a count of what waits in it.
fn header_tab<'a>(
    ctx: crate::ctx::Ctx<'a>,
    label: &'static str,
    chosen: bool,
    waiting: &str,
    message: Option<Message>,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let (bright, secondary, hover) = (theme.channel_white, theme.secondary, theme.hover);
    let chosen_ground = if theme.bonfire {
        theme.grey(0x3d, 0x3d)
    } else {
        theme.active
    };
    let mut face = row![text(label).size(16).font(MEDIUM)]
        .spacing(8)
        .align_y(Alignment::Center);
    if !waiting.is_empty() {
        face = face.push(controls::count_pill(
            theme,
            waiting,
            controls::RAIL_COUNT,
            None,
        ));
    }
    button(
        container(face)
            .padding([0, 12])
            .height(32)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .on_press_maybe(message)
    .style(move |_, status| {
        let lit = controls::lights(status);
        button::Style {
            background: if chosen {
                Some(chosen_ground.into())
            } else if lit {
                Some(hover.into())
            } else {
                None
            },
            text_color: if chosen || lit { bright } else { secondary },
            border: crate::style::round(8),
            ..Default::default()
        }
    })
    .into()
}

/// The friends list, or the Add Friend page, beside Active Now when
/// there's room for it.
pub fn friends_screen<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let wide = crate::active_now::active_now_fits(ctx);
    let list = if add_page(ctx) {
        add_friend_page(ctx)
    } else {
        friends_list(ctx)
    };
    if !wide {
        return list;
    }
    row![
        container(list).width(Length::Fill).clip(true),
        crate::active_now::view(ctx)
    ]
    .into()
}

fn friends_list<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    if ctx.friends.tab == Tab::Blocked {
        return blocked_list(ctx);
    }
    let theme = ctx.look.theme;
    let state = ctx.state;
    if state.friends.is_empty() {
        return ctx.look.empty_screen(
            Icon::Friends,
            tr("No friends yet"),
            tr("Add someone with their Discord username."),
            Some((tr("Add a friend"), Message::Friends(Event::OpenAdd))),
        );
    }
    let shown = friends_shown(ctx);
    let search = friends_search_box(ctx);
    // Discord's heading, with an em dash, 16 px over and under it.
    let heading = list_heading(
        ctx,
        format!(
            "{} \u{2014} {}",
            if ctx.friends.tab == Tab::All {
                tr("All friends")
            } else {
                tr("Online")
            },
            shown.len()
        ),
    );
    // Discord's list runs to the Active Now divider, so its scroll bar
    // sits there; the field, note and heading keep 16 px off it themselves.
    // The rows start 10 px further left than the rest and pad themselves back,
    // so a picture's ring or decoration isn't cut off at the list's edge.
    let mut page = column![].padding(Padding {
        top: 12.0,
        left: 14.0,
        right: 0.0,
        bottom: 0.0,
    });
    // Discord's note shows once some account is blocked or ignored.
    let anyone = !ctx.state.discord_blocked.is_empty() || !ctx.state.discord_ignored.is_empty();
    if anyone
        && let Some(user) = &state.discord_user
        && !ctx.layout.blocked_notice_closed.contains(user)
    {
        page = page
            .push(container(blocked_note(ctx)).padding(Padding::ZERO.left(10)))
            .push(Space::new().height(4));
    }
    page = page
        .push(container(search).padding(Padding::ZERO.left(10).right(16).bottom(8)))
        .push(heading)
        .height(Length::Fill);
    if shown.is_empty() {
        let words = if ctx.friends.filter.is_empty() {
            tr("None of your friends are around right now.")
        } else {
            tr("No friend's name matches that.")
        };
        page = page.push(container(text(words).size(14).color(theme.secondary)).padding([0, 8]));
    }
    let scroll = ctx
        .friends
        .scroll
        .unwrap_or(Scroll::new(ctx.look.window.height));
    let (first, last) = scroll.range(shown.len(), ROW, 0.0);
    let total = shown.len() as f32 * ROW + 16.0;
    let spots = voice_spots(state);
    let mut rows = Rows::new(total);
    for (index, friend) in shown.iter().enumerate().take(last).skip(first) {
        rows.push(
            crate::app::key(&friend.id),
            index as f32 * ROW,
            ROW,
            container(friend_row(
                ctx,
                friend,
                spots.get(friend.id.as_str()).copied(),
            ))
            .padding(Padding::ZERO.right(26)),
        );
    }
    let list = scroll_view(rows)
        .id(iced::widget::Id::new(LIST))
        .on_scroll(|viewport| Message::Friends(Event::Scrolled(Scroll::of(viewport))))
        .height(Length::Fill)
        .style(thick_scrollbar(theme));
    page.push(list).into()
}

/// A friends list's heading: its name and how many, 50 px tall in all.
fn list_heading<'a>(ctx: crate::ctx::Ctx<'a>, words: String) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    container(text(words).size(14).font(MEDIUM).color(if theme.bonfire {
        theme.nav_open
    } else {
        theme.text
    }))
    .height(50)
    .padding(Padding::ZERO.top(16).left(10))
    .into()
}

/// Discord's note over the friends: accounts blocked or ignored are in
/// the settings. It can be closed.
fn blocked_note<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let link = button(
        text(tr("Go to Settings"))
            .size(15)
            .font(SEMIBOLD)
            .color(theme.link),
    )
    .padding(0)
    .on_press(Message::Friends(Event::Settings))
    .style(controls::ink_style(theme.link, theme.link));
    let note = container(
        row![
            ctx.look.glyph(Icon::CircleInfoFilled, 20, theme.secondary),
            row![
                text(tr("Looking for accounts you've blocked or ignored?"))
                    .size(15)
                    .font(SEMIBOLD)
                    .color(theme.text),
                link
            ]
            .spacing(4)
            .width(Length::Fill),
            ctx.look
                .icon_button(Icon::X, tr("Dismiss"), Message::Friends(Event::DismissNote))
                .size(28.0, 18)
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(Padding::ZERO.left(16).right(12))
    .height(59)
    .width(Length::Fill)
    .align_y(Alignment::Center)
    .style(move |_| rounded(theme.sunken, 8.0));
    container(note)
        .padding(Padding::ZERO.left(6).right(20))
        .into()
}

/// Discord's Add Friend page, in place of the list while its tab is
/// chosen: the title, then the username and its button in one box.
/// FriendCodes: the links that add this account as a friend, one more of
/// them, and an end to all of them.
fn friend_codes<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    use yapfast_core::chat::FriendCodesAsk;
    let theme = ctx.look.theme;
    let state = ctx.state;
    let busy = state.friend_codes_busy;
    let ask = |ask| (!busy).then_some(Message::Friends(Event::Codes(ask)));
    let codes = match &state.friend_codes {
        Some(Ok(codes)) => codes.as_slice(),
        _ => &[],
    };
    let mut part = column![
        text(tr("Your Friend Links"))
            .size(20)
            .font(BOLD)
            .color(theme.text),
        text(tr(
            "Anyone who opens one becomes your friend at once. Each ends by itself after a few uses or days."
        ))
        .size(14)
        .color(theme.secondary),
    ]
    .spacing(8);
    let mut buttons = row![
        action(
            theme,
            tr("Make a Link"),
            Kind::Primary,
            ask(FriendCodesAsk::Make)
        )
        .small()
    ]
    .spacing(8);
    if state.friend_codes.is_none() {
        buttons = buttons.push(
            action(theme, tr("Show My Links"), Kind::Plain, ask(FriendCodesAsk::List)).small(),
        );
    }
    if !codes.is_empty() {
        buttons = buttons.push(
            action(theme, tr("End All"), Kind::Danger, ask(FriendCodesAsk::EndAll)).small(),
        );
    }
    part = part.push(Space::new().height(4)).push(buttons);
    if let Some(Err(error)) = &state.friend_codes {
        part = part.push(text(error.as_str()).size(13).color(theme.danger_text));
    }
    if matches!(&state.friend_codes, Some(Ok(codes)) if codes.is_empty()) && !busy {
        part = part.push(text(tr("You have no links now.")).size(14).color(theme.muted));
    }
    let now = yapfast_core::clock::now_ms() / 1000;
    let twelve = ctx.layout.prefs.twelve_hour();
    for code in codes {
        let ends = code.ends.map_or_else(String::new, |at| {
            i18n::fill(
                tr("Ends {}"),
                &[&yapfast_core::clock::calendar(at, now, twelve)],
            )
        });
        let uses = i18n::fill(tr("Used {} of {}"), &[&code.uses, &code.most]);
        let (ground, line) = (theme.surface_higher(), theme.border_subtle());
        part = part.push(
            container(
                row![
                    column![
                        text(format!("discord.gg/{}", code.code))
                            .size(15)
                            .font(SEMIBOLD)
                            .color(theme.strong()),
                        text(format!("{uses} · {ends}")).size(12).color(theme.muted),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    action(
                        theme,
                        tr("Copy"),
                        Kind::Plain,
                        Some(Message::Friends(Event::CopyCode(code.code.clone())))
                    )
                    .small(),
                ]
                .align_y(Alignment::Center),
            )
            .padding(12)
            .width(Length::Fill)
            .style(move |_| crate::style::outlined(ground, line, 8.0)),
        );
    }
    part.into()
}

fn add_friend_page<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let Some(dialog_state) = ctx.state.add_friend.as_ref() else {
        return Space::new().into();
    };
    let sending = dialog_state.sending;
    let name = &ctx.friends.add_name;
    let ready = !sending && !name.is_empty();
    let (ink, hint, selection) = (theme.text, theme.muted, theme.selection);
    let mut input = iced::widget::text_input(tr("Enter a username"), name)
        .id(iced::widget::Id::new(ADD_FIELD))
        .size(15)
        .padding(12)
        .width(Length::Fill)
        .on_input(|text| Message::Friends(Event::AddName(text)))
        .style(move |_, _| iced::widget::text_input::Style {
            background: iced::Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            icon: ink,
            placeholder: hint,
            value: ink,
            selection,
        });
    if ready {
        input = input.on_submit(Message::Friends(Event::Send));
    }
    let send = action(
        theme,
        tr("Send Friend Request"),
        Kind::Primary,
        ready.then_some(Message::Friends(Event::Send)),
    )
    .small()
    .height(32.0);
    let (ground, line) = if theme.bonfire {
        (theme.ink(0x16161a, 0x000000), theme.ink(0x303035, 0x242426))
    } else {
        (theme.sunken, theme.line)
    };
    // 56 px inside its 1 px border, the button 12 px from the right edge.
    let field = container(
        row![input, send]
            .spacing(12)
            .padding(Padding::ZERO.right(12))
            .align_y(Alignment::Center),
    )
    .height(58)
    .width(Length::Fill)
    .align_y(Alignment::Center)
    .style(move |_| crate::style::outlined(ground, line, 8.0));
    let mut page = column![
        container(text(tr("Add Friend")).size(20).font(BOLD).color(theme.text))
            .height(24)
            .align_y(Alignment::Center),
        container(
            text(tr("You can add friends with their Discord username."))
                .size(15)
                .font(SEMIBOLD)
                .color(theme.text)
        )
        .height(20)
        .align_y(Alignment::Center),
        Space::new().height(8),
        field,
    ]
    .spacing(7)
    .padding(Padding {
        top: 20.0,
        left: 30.0,
        right: 30.0,
        bottom: 0.0,
    });
    let (note, ink) = match dialog_state {
        AddFriend { sending: true, .. } => (tr("Sending...").to_owned(), theme.muted),
        AddFriend {
            outcome: Some(Ok(name)),
            ..
        } => (
            i18n::fill(tr("Sent {} a friend request."), &[&name]),
            theme.live,
        ),
        AddFriend {
            outcome: Some(Err(error)),
            ..
        } => (error.clone(), theme.danger),
        _ => (String::new(), theme.muted),
    };
    if !note.is_empty() {
        page = page.push(text(note).size(13).color(ink));
    }
    if ctx.layout.extras.on(crate::extras::FRIEND_CODES) && ctx.state.discord_user.is_some() {
        page = page
            .push(Space::new().height(24))
            .push(friend_codes(ctx));
    }
    // What plugins add under the box (`friends.add`), as Discord's own
    // sections there; the page scrolls once they outgrow it.
    #[cfg(feature = "plugins")]
    {
        let sections = crate::plugin_slots::friends_add_sections(ctx);
        if !sections.is_empty() {
            page = page.push(Space::new().height(13));
            for section in sections {
                page = page.push(section);
            }
            return scroll_view(page.padding(Padding {
                top: 20.0,
                left: 30.0,
                right: 30.0,
                bottom: 20.0,
            }))
            .height(Length::Fill)
            .style(thick_scrollbar(theme))
            .into();
        }
    }
    page.height(Length::Fill).into()
}

/// A friend in the list: ruled from the one above unless pointed at; a
/// click opens their DM.
fn friend_row<'a>(
    ctx: crate::ctx::Ctx<'a>,
    friend: &'a Friend,
    spot: Option<Spot<'a>>,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let pointed = ctx.pointed.member.as_deref() == Some(friend.id.as_str());
    let surface = if pointed { theme.hover } else { theme.chat };
    let presence = friend.presence.unwrap_or(Presence::Offline);
    let face = Face::new(friend.avatar.as_deref(), &friend.name, 32.0)
        .decoration(
            ctx.state.cosmetics.decoration(friend.decoration.as_deref()),
            pointed,
        )
        .dot(Some((presence, rgb(surface), Point::new(19.0, 19.0))));
    // Their name style: its font at rest, its colours while pointed at,
    // as a DM's row draws it.
    let style = crate::looks::name_look(
        ctx.state.cosmetics.style(friend.style.as_deref()),
        &friend.name,
        false,
        theme.dark,
    );
    #[cfg(feature = "plugins")]
    let marked = crate::plugin_slots::friend_mark(ctx, &friend.id);
    #[cfg(feature = "plugins")]
    let shown_name =
        marked
            .name
            .unwrap_or(ctx.layout.display_name(ctx.state, &friend.id, &friend.name));
    #[cfg(not(feature = "plugins"))]
    let shown_name = ctx.layout.display_name(ctx.state, &friend.id, &friend.name);
    let name = ctx.person_name(
        shown_name,
        crate::people::NameInk::new(16.0, 600, theme.channel_white)
            .style(style.as_ref())
            .plain(!pointed),
    );
    // Their server tag, and their username under the pointer.
    let (tag, username) = known_names(ctx, &friend.id);
    let mut title = row![name].spacing(4).align_y(Alignment::Center);
    if let Some(tag) = ctx.state.cosmetics.tag(tag.as_ref()) {
        title = title.push(ctx.tag_chip(
            &tag.text,
            tag.badge.as_deref(),
            crate::looks::Chip {
                size: 12.0,
                font: SEMIBOLD,
                height: 16.0,
                pad: 4.0,
                radius: 4.0,
                fill: crate::style::CHIP,
                ink: theme.text,
            },
            1.0,
        ));
    }
    if pointed && let Some(username) = username {
        title = title.push(ctx.cover(
            crate::privacy::Detail::Usernames,
            container(
                text(username)
                    .size(14)
                    .line_height(iced::Pixels(16.0))
                    .font(MEDIUM)
                    .color(theme.nav_open),
            )
            .padding(Padding::ZERO.left(1)),
        ));
    }
    let name: Element<'a, Message> = title.into();
    // A plugin's badges after the name.
    #[cfg(feature = "plugins")]
    let name: Element<'a, Message> = if marked.badges.is_empty() {
        name
    } else {
        let mut line = row![name].spacing(4).align_y(Alignment::Center);
        for badge in marked.badges {
            line = line.push(badge);
        }
        line.into()
    };
    let status = Status::of(friend.activity.as_deref());
    let (font, ink) = (
        theme.font("small", MEDIUM),
        if theme.bonfire {
            theme.nav_read
        } else {
            theme.muted
        },
    );
    // Being in voice stands in place of what else they're up to.
    let sub: Element<'a, Message> = match (spot, status.is_empty()) {
        (Some(spot), _) => ctx.voice_spot(spot, 14.0, font, ink),
        (None, false) => ctx.status_line(status, StatusInk::words(14.0, font, ink)),
        (None, true) => text(presence_word(presence))
            .size(theme.type_size("small", 14.0))
            .font(font)
            .color(ink)
            .into(),
    };
    let sub = ctx.cover(crate::privacy::Detail::Statuses, sub);
    let message = Message::Friends(Event::Message(friend.id.clone()));
    // Discord's buttons, 10 px apart, the second the friend's menu behind a
    // kebab.
    let round = |icon, label, message: Message| {
        let face = button(ctx.look.glyph(icon, 20, theme.secondary).boxed(36))
            .padding(0)
            .width(36)
            .height(36)
            .on_press(message)
            .style(lit_style(None, theme.active, 18.0));
        iced::widget::tooltip(
            face,
            controls::tip(theme, label),
            iced::widget::tooltip::Position::Top,
        )
        .gap(6)
    };
    let buttons = row![
        round(Icon::MessageCircle, tr("Message"), message.clone()),
        round(
            Icon::EllipsisVertical,
            tr("More"),
            Message::Friends(Event::Menu(friend.id.clone()))
        )
    ]
    .spacing(10);
    // The face's top is the name's, not the row's middle.
    let words = column![
        container(name).height(20).align_y(Alignment::Center),
        container(sub).height(18).align_y(Alignment::Center),
    ]
    // Half a pixel under it, as text rounds down and pictures up.
    .padding(Padding::ZERO.top(1))
    .width(Length::Fill);
    let content = container(
        row![row![ctx.face(face), words].spacing(12), buttons]
            .spacing(12)
            .align_y(Alignment::Center),
    )
    .padding([0, 10])
    .height(ROW - 1.0)
    .align_y(Alignment::Center);
    let ground = theme.hover;
    let row_face = button(content)
        .padding(0)
        .width(Length::Fill)
        .on_press(message)
        .style(crate::controls::lit_style(None, ground, 8.0));
    // Discord rules the rows from 16 px in to 10 px short of the right.
    let line = if pointed {
        iced::Color::TRANSPARENT
    } else if theme.bonfire {
        theme.border_subtle()
    } else {
        theme.line
    };
    let layers = column![
        container(controls::bar(line, Length::Fill, 1)).padding(Padding::ZERO.left(16).right(10)),
        row_face
    ];
    let id = friend.id.clone();
    let area = mouse_area(layers)
        .on_enter(Message::Members(crate::members::Event::Point(
            friend.id.clone(),
            true,
        )))
        .on_exit(Message::Members(crate::members::Event::Point(
            friend.id.clone(),
            false,
        )));
    let row: Element<'a, Message> =
        RightPress::new(area, move |_| Message::Friends(Event::Menu(id.clone()))).into();
    // A plugin's lines on hover.
    #[cfg(feature = "plugins")]
    if !marked.tip.is_empty() {
        return iced::widget::tooltip(
            row,
            controls::tip(theme, marked.tip),
            iced::widget::tooltip::Position::Bottom,
        )
        .into();
    }
    row
}

/// A person's server tag and username, as far as Discord named them.
fn known_names(
    ctx: crate::ctx::Ctx<'_>,
    user: &str,
) -> (Option<yapfast_core::chat::ServerTag>, Option<String>) {
    let Some(names) = &ctx.state.discord_names else {
        return (None, None);
    };
    let names = names.read();
    (
        yapfast_core::discord::server_tag(names.server_tag(user).cloned()),
        names.username(user).map(str::to_owned),
    )
}

/// The dialog that adds a Discord friend by username.
pub fn add_friend_view<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let dialog_state = ctx.state.add_friend.as_ref()?;
    if add_page(ctx) {
        return None;
    }
    let theme = ctx.look.theme;
    let close = button(ctx.look.glyph(Icon::X, 18, theme.secondary).boxed(28))
        .padding(0)
        .on_press(Message::Friends(Event::CloseAdd))
        .style(lit_style(None, theme.hover, 6.0));
    let sending = dialog_state.sending;
    let name = &ctx.friends.add_name;
    let mut input = field(theme, ADD_FIELD, tr("Username"), name, false, true)
        .size(15)
        .padding(10)
        .on_input(|text| Message::Friends(Event::AddName(text)));
    if !sending && !name.is_empty() {
        input = input.on_submit(Message::Friends(Event::Send));
    }
    let send = action(
        theme,
        tr("Send request"),
        Kind::Primary,
        (!sending && !name.is_empty()).then_some(Message::Friends(Event::Send)),
    );
    let mut body = column![
        row![
            text(tr("Add a friend"))
                .size(18)
                .font(BOLD)
                .color(theme.text)
                .width(Length::Fill),
            close
        ]
        .align_y(Alignment::Center),
        text(tr(
            "Send someone a friend request on Discord with their username."
        ))
        .size(14)
        .color(theme.secondary),
        row![input, send].spacing(8).align_y(Alignment::Center),
    ]
    .spacing(12)
    .padding(20);
    let (note, ink) = match dialog_state {
        AddFriend { sending: true, .. } => (tr("Sending...").to_owned(), theme.muted),
        AddFriend {
            outcome: Some(Ok(name)),
            ..
        } => (
            i18n::fill(tr("Sent {} a friend request."), &[&name]),
            theme.live,
        ),
        AddFriend {
            outcome: Some(Err(error)),
            ..
        } => (error.clone(), theme.danger),
        _ => (String::new(), theme.muted),
    };
    if !note.is_empty() {
        body = body.push(text(note).size(14).color(ink));
    }
    let width = ADD_WIDTH.min(ctx.look.window.width - 48.0);
    Some(dialog(
        theme,
        body.into(),
        width,
        Message::Friends(Event::CloseAdd),
    ))
}

/// The friends shown: those around, or all, whose names hold the
/// search's text.
fn friends_shown<'a>(ctx: crate::ctx::Ctx<'a>) -> Vec<&'a Friend> {
    let query = ctx.friends.filter.trim().to_lowercase();
    let all = ctx.friends.tab == Tab::All;
    #[cfg_attr(
        not(feature = "plugins"),
        allow(unused_mut, reason = "only a plugin orders or hides friends")
    )]
    let mut shown: Vec<&'a Friend> = ctx
        .state
        .friends
        .iter()
        .filter(|friend| all || around(friend))
        .filter(|friend| {
            query.is_empty()
                || friend.name.to_lowercase().contains(&query)
                || ctx
                    .layout
                    .nickname(ctx.state, &friend.id)
                    .is_some_and(|nickname| nickname.to_lowercase().contains(&query))
        })
        .collect();
    // What plugins mark friends with (`ui.mark_place` `friend`): hidden ones
    // leave the list, and an order sorts the rest, Gabbro's after them.
    #[cfg(feature = "plugins")]
    crate::plugin_slots::order_friends(ctx.state, &mut shown);
    shown
}

/// The blocked accounts whose display name or username holds the search's text.
fn blocked_shown<'a>(ctx: crate::ctx::Ctx<'a>) -> Vec<&'a Blocked> {
    let query = ctx.friends.filter.trim().to_lowercase();
    ctx.state
        .discord_blocked
        .iter()
        .filter(|person| {
            query.is_empty()
                || person.name.to_lowercase().contains(&query)
                || person
                    .username
                    .as_deref()
                    .is_some_and(|username| username.to_lowercase().contains(&query))
        })
        .collect()
}

/// The search field shared by the friends and blocked tabs.
fn friends_search_box<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    // Discord's field: a 1 px border, a magnifier, 40 px in all.
    let (ink, hint, selection) = if theme.bonfire {
        (
            theme.nav_open,
            theme.ink(0x84858d, 0x7d7e87),
            theme.selection,
        )
    } else {
        (theme.text, theme.muted, theme.selection)
    };
    let input = iced::widget::text_input(tr("Search"), &ctx.friends.filter)
        .id(iced::widget::Id::new(SEARCH))
        .size(16)
        .line_height(iced::Pixels(20.0))
        .padding(0)
        .on_input(|text| Message::Friends(Event::Filter(text)))
        .style(move |_, _| iced::widget::text_input::Style {
            background: iced::Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            icon: ink,
            placeholder: hint,
            value: ink,
            selection,
        });
    let (ground, line) = if theme.bonfire {
        (theme.ink(0x16161a, 0x000000), theme.border_normal())
    } else {
        (theme.sunken, iced::Color::TRANSPARENT)
    };
    container(
        row![
            ctx.look.glyph(Icon::Search, 16, theme.secondary),
            container(input).padding(Padding::ZERO.top(1))
        ]
            .spacing(11)
            .align_y(Alignment::Center),
    )
    .padding([0, 12])
    .height(40)
    .width(Length::Fill)
    .align_y(Alignment::Center)
    .style(move |_| crate::style::outlined(ground, line, 8.0))
    .into()
}

/// The Blocked tab on the friends screen.
fn blocked_list<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let shown = blocked_shown(ctx);
    let heading = container(
        text(i18n::fill(tr("Blocked \u{2014} {}"), &[&shown.len()]))
            .size(14)
            .font(SEMIBOLD)
            .color(theme.text),
    )
    .height(42)
    .padding(Padding::ZERO.top(7).left(10))
    .align_y(Alignment::Center);
    let mut page = column![
        container(friends_search_box(ctx)).padding(Padding::ZERO.left(10).right(16)),
        heading,
    ]
    .spacing(8)
    .padding(Padding {
        top: 16.0,
        left: 14.0,
        right: 0.0,
        bottom: 0.0,
    })
    .height(Length::Fill);
    if shown.is_empty() {
        let words = if ctx.friends.filter.is_empty() {
            tr("You haven't blocked anyone.")
        } else {
            tr("No blocked account matches that.")
        };
        page = page.push(container(text(words).size(14).color(theme.secondary)).padding([0, 8]));
    }
    let scroll = ctx
        .friends
        .scroll
        .unwrap_or(Scroll::new(ctx.look.window.height));
    let (first, last) = scroll.range(shown.len(), ROW, 0.0);
    let total = shown.len() as f32 * ROW + 16.0;
    let mut rows = Rows::new(total);
    for (index, person) in shown.iter().enumerate().take(last).skip(first) {
        rows.push(
            crate::app::key(&person.id),
            index as f32 * ROW,
            ROW,
            container(blocked_row(ctx, person)).padding(Padding::ZERO.right(16)),
        );
    }
    let list = scroll_view(rows)
        .id(iced::widget::Id::new(LIST))
        .on_scroll(|viewport| Message::Friends(Event::Scrolled(Scroll::of(viewport))))
        .height(Length::Fill)
        .style(thick_scrollbar(theme));
    page.push(list).into()
}

/// A blocked account's row on the Friends screen's Blocked tab.
fn blocked_row<'a>(ctx: crate::ctx::Ctx<'a>, person: &'a Blocked) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let pointed = ctx.pointed.member.as_deref() == Some(person.id.as_str());
    let face = Face::new(person.avatar.as_deref(), &person.name, 32.0);
    let name = ctx.person_name(
        &person.name,
        crate::people::NameInk::new(16.0, 700, theme.text),
    );
    let sub_text = person.username.as_deref().unwrap_or(tr("Blocked"));
    let sub = ctx.cover(
        crate::privacy::Detail::Usernames,
        text(sub_text)
            .size(theme.type_size("small", 13.0))
            .font(theme.font("small", crate::fonts::REGULAR))
            .color(theme.muted),
    );
    let unblock = action(
        theme,
        tr("Unblock"),
        Kind::Plain,
        Some(Message::Friends(Event::Unblock(person.id.clone()))),
    )
    .small();
    let content = row![ctx.person(Person::new(face, name).sub(sub)), unblock,]
        .spacing(12)
        .padding(Padding::ZERO.left(10).right(20))
        .height(ROW)
        .align_y(Alignment::Center);
    let ground = if pointed {
        theme.hover
    } else {
        iced::Color::TRANSPARENT
    };
    let row_face = container(content)
        .width(Length::Fill)
        .style(move |_| rounded(ground, 8.0));
    let line = if theme.bonfire {
        theme.ink(0x28282d, 0x1e1e20)
    } else {
        theme.line
    };
    let mut layers = stack![row_face];
    if !pointed {
        layers = layers.push(
            container(controls::bar(line, Length::Fill, 1))
                .padding(Padding::ZERO.left(10).right(20)),
        );
    }
    let id = person.id.clone();
    let area = mouse_area(layers)
        .on_enter(Message::Members(crate::members::Event::Point(
            person.id.clone(),
            true,
        )))
        .on_exit(Message::Members(crate::members::Event::Point(
            person.id.clone(),
            false,
        )));
    RightPress::new(area, move |_| Message::Friends(Event::Menu(id.clone()))).into()
}
