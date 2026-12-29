//! The windows of the built-in plugins: ServerInfo's, and the message
//! logger's log of everything deleted and edited, with a search and the
//! ghost pings on a tab of their own.

use iced::{
    Alignment, Element, Length, Padding, Task,
    widget::{Space, button, column, container, row, text},
};
use yapfast_core::{
    application::{Action, ServerFacts},
    i18n::{self, later, tr},
    message_log::{self, Logged},
};

use crate::{
    app::{App, Message},
    controls,
    ctx::Ctx,
    fonts::{MEDIUM, SEMIBOLD},
    pictures::Icon,
};

/// The one open.
pub enum Card {
    Server(Box<ServerFacts>),
    Log(Log),
}

#[derive(Default)]
pub struct Log {
    tab: Tab,
    query: String,
    listed: Vec<Logged>,
    shown: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Deleted,
    Edited,
    Pings,
}

#[derive(Clone, Debug)]
pub enum Event {
    Close,
    /// ServerInfo of a server, by its server id.
    Server(String),
    Log,
    Tab(Tab),
    Find(String),
    /// More of a long log.
    More,
    /// Goes to a message, by its server's id, its channel's and its own.
    Jump(Option<String>, String, String),
    /// The log forgets one.
    Forget(String, String),
    Copy(String),
    Person(String),
}

/// How many entries show at first, and each time more are asked for.
const PAGE: usize = 60;
const SEARCH: &str = "message-log-search";

fn sent(event: Event) -> Message {
    Message::ExtraCard(event)
}

/// A message's room, as the rest of the window names it.
fn room_of(guild: Option<&str>, channel: &str) -> String {
    yapfast_core::discord::room_id(guild.unwrap_or(yapfast_core::discord::DM_GUILD), channel)
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Close => app.extra = None,
        Event::Server(server) => {
            app.extra = app
                .client
                .app
                .server_facts(&server)
                .map(|facts| Card::Server(Box::new(facts)));
        }
        Event::Log => {
            app.extra = Some(Card::Log(Log {
                listed: message_log::all(),
                shown: PAGE,
                ..Log::default()
            }));
            return iced::widget::operation::focus(iced::widget::Id::new(SEARCH));
        }
        Event::Tab(tab) => {
            if let Some(Card::Log(log)) = &mut app.extra {
                (log.tab, log.shown) = (tab, PAGE);
            }
        }
        Event::Find(query) => {
            if let Some(Card::Log(log)) = &mut app.extra {
                (log.query, log.shown) = (query, PAGE);
            }
        }
        Event::More => {
            if let Some(Card::Log(log)) = &mut app.extra {
                log.shown += PAGE;
            }
        }
        Event::Jump(guild, channel, id) => {
            app.extra = None;
            app.client.dispatch(Action::JumpInRoom {
                room: room_of(guild.as_deref(), &channel),
                item: format!("d:{id}"),
            });
            return Task::batch([app.close_settings(), app.sync()]);
        }
        Event::Forget(channel, id) => {
            message_log::forget(&channel, id.parse().unwrap_or_default());
            if let Some(Card::Log(log)) = &mut app.extra {
                log.listed
                    .retain(|one| one.channel != channel || one.id != id);
            }
            app.client.dispatch(Action::Extras(app.layout.extras.flags()));
            return app.sync();
        }
        Event::Copy(words) => return iced::clipboard::write(words),
        Event::Person(user) => {
            let at = app.pressed.get();
            return app.open_card(user, at);
        }
    }
    Task::none()
}

/// The pictures the open one shows.
pub fn pictures(app: &App) -> Vec<String> {
    match &app.extra {
        Some(Card::Server(facts)) => facts
            .icon
            .iter()
            .chain(&facts.banner)
            .chain(facts.owner.iter().map(|(_, _, picture)| picture))
            .chain(facts.friends.iter().map(|(_, _, picture)| picture))
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

pub fn view<'a>(card: Option<&'a Card>, ctx: Ctx<'a>) -> Option<Element<'a, Message>> {
    Some(match card? {
        Card::Server(facts) => server(facts, ctx),
        Card::Log(log) => log_window(log, ctx),
    })
}

fn server<'a>(facts: &'a ServerFacts, ctx: Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let icon = ctx.avatar_drawn(facts.icon.as_deref(), &facts.name, &facts.name, 48.0, 14.0, 1.0);
    let title = row![
        icon,
        text(facts.name.as_str())
            .size(20)
            .font(SEMIBOLD)
            .color(theme.strong())
            .wrapping(text::Wrapping::None),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let head = ctx
        .look
        .dialog_head_of(title.into(), sent(Event::Close), tr("Close"));
    let twelve = ctx.layout.prefs.twelve_hour();
    let day = |at: Option<u64>| {
        at.map(|at| {
            format!(
                "{} {}",
                yapfast_core::clock::day(at),
                yapfast_core::clock::time_on(at, twelve)
            )
        })
    };
    let fact = |name: &'static str, said: String| -> Element<'a, Message> {
        column![
            text(tr(name)).size(14).font(SEMIBOLD).color(theme.strong()),
            text(said).size(14).color(theme.text),
        ]
        .spacing(4)
        .width(Length::Fill)
        .into()
    };
    let mut facts_shown: Vec<Element<'a, Message>> = Vec::new();
    if let Some((id, name, picture)) = &facts.owner {
        facts_shown.push(
            column![
                text(tr("Owner")).size(14).font(SEMIBOLD).color(theme.strong()),
                person(ctx, id, name, picture),
            ]
            .spacing(4)
            .width(Length::Fill)
            .into(),
        );
    }
    let mut add = |name: &'static str, said: Option<String>| {
        if let Some(said) = said {
            facts_shown.push(fact(name, said));
        }
    };
    add(later("Created"), day(facts.made));
    add(later("You joined"), day(facts.joined));
    add(later("Members"), facts.members.map(|count| count.to_string()));
    add(
        later("Boosts"),
        Some(i18n::fill(tr("{} (Level {})"), &[&facts.boosts, &facts.level])),
    );
    add(later("Channels"), Some(facts.channels.to_string()));
    add(later("Roles"), Some(facts.roles.to_string()));
    add(
        later("Emoji and stickers"),
        Some(i18n::fill(tr("{} and {}"), &[&facts.emoji, &facts.stickers])),
    );
    add(
        later("Invite link"),
        facts.vanity.as_ref().map(|code| format!("discord.gg/{code}")),
    );
    let mut grid = column![].spacing(16);
    let mut facts_shown = facts_shown.into_iter();
    while let Some(first) = facts_shown.next() {
        let second = facts_shown
            .next()
            .unwrap_or_else(|| Space::new().width(Length::Fill).into());
        grid = grid.push(row![first, second].spacing(16));
    }
    let mut body: Vec<Element<'a, Message>> = vec![head];
    if let Some(banner) = facts
        .banner
        .as_deref()
        .and_then(|url| ctx.picture(url, 432, 243, true))
    {
        body.push(
            crate::widgets::Pic::new(banner, iced::Size::new(432.0, 243.0))
                .radius(8.0)
                .into(),
        );
    }
    body.push(container(grid).padding([8, 0]).into());
    if !facts.friends.is_empty() {
        let mut friends = column![
            text(i18n::fill(
                tr("Friends here — {}"),
                &[&facts.friends.len()]
            ))
            .size(14)
            .font(SEMIBOLD)
            .color(theme.strong())
        ]
        .spacing(8);
        for (id, name, picture) in facts.friends.iter().take(60) {
            friends = friends.push(person(ctx, id, name, picture));
        }
        body.push(friends.into());
    }
    ctx.look.framed(body, 480.0, sent(Event::Close))
}

/// A person's face and name, which open their profile.
fn person<'a>(ctx: Ctx<'a>, id: &'a str, name: &'a str, picture: &'a str) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    button(
        row![
            ctx.avatar(Some(picture), name, 20.0, 10.0, 1.0),
            text(name)
                .size(14)
                .font(MEDIUM)
                .wrapping(text::Wrapping::None)
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(0)
    .on_press(sent(Event::Person(id.to_owned())))
    .style(controls::ink_style(theme.text, theme.strong()))
    .into()
}

fn log_window<'a>(log: &'a Log, ctx: Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let query = log.query.trim().to_lowercase();
    let place = |one: &Logged| -> String {
        let room = room_of(one.guild.as_deref(), &one.channel);
        let known = ctx.state.rooms.iter().find(|known| known.id == room);
        let server = ctx
            .state
            .servers
            .iter()
            .find(|server| server.channels.contains(&room));
        match (known, server) {
            (Some(known), Some(server)) => format!("#{} — {}", known.name, server.name),
            (Some(known), None) => known.name.clone(),
            _ => tr("Somewhere you can't see").to_owned(),
        }
    };
    let fits = |one: &&Logged| {
        let tab = match log.tab {
            Tab::All => true,
            Tab::Deleted => one.deleted,
            Tab::Edited => !one.before.is_empty(),
            Tab::Pings => one.pinged,
        };
        tab && (query.is_empty()
            || one.author.to_lowercase().contains(&query)
            || one.said.to_lowercase().contains(&query)
            || one
                .before
                .iter()
                .any(|said| said.to_lowercase().contains(&query))
            || place(one).to_lowercase().contains(&query))
    };
    let mut found = log.listed.iter().filter(fits);
    let tab = |tab: Tab, words: &'static str| {
        let here = log.tab == tab;
        button(
            text(tr(words))
                .size(14)
                .font(MEDIUM)
                .color(if here { theme.strong() } else { theme.secondary }),
        )
        .padding([6, 12])
        .style(controls::lit_style(
            here.then(|| theme.grey(0x33, 0x33)),
            theme.grey(0x1f, 0x1f),
            8.0,
        ))
        .on_press(sent(Event::Tab(tab)))
    };
    let tabs = row![
        tab(Tab::All, later("All")),
        tab(Tab::Deleted, later("Deleted")),
        tab(Tab::Edited, later("Edited")),
        tab(Tab::Pings, later("Ghost Pings")),
    ]
    .spacing(4);
    let find = iced::widget::stack![
        controls::field(
            theme,
            SEARCH,
            tr("Search messages, people and channels"),
            &log.query,
            false,
            true
        )
        .padding(Padding {
            top: 10.0,
            right: 12.0,
            bottom: 10.0,
            left: 36.0,
        })
        .on_input(|query| sent(Event::Find(query))),
        container(ctx.look.glyph(Icon::Search, 16, theme.secondary))
            .padding(Padding::ZERO.left(12).top(12)),
    ];
    let mut list = column![].spacing(4).width(Length::Fill);
    let mut any = false;
    for one in found.by_ref().take(log.shown) {
        any = true;
        list = list.push(entry(ctx, one, place(one)));
    }
    if !any {
        list = list.push(
            container(
                text(if log.listed.is_empty() {
                    tr("Nothing yet. Messages people delete or edit show up here.")
                } else {
                    tr("Nothing matches.")
                })
                .size(14)
                .color(theme.muted),
            )
            .center_x(Length::Fill)
            .padding([32, 0]),
        );
    }
    if found.next().is_some() {
        list = list.push(
            container(
                controls::action(
                    theme,
                    tr("Show More"),
                    controls::Kind::Plain,
                    Some(sent(Event::More)),
                )
                .small(),
            )
            .center_x(Length::Fill)
            .padding([8, 0]),
        );
    }
    let list = crate::widgets::scroll_view(container(list).padding(Padding::ZERO.right(8)))
        .height((ctx.look.window.height - 260.0).clamp(160.0, 560.0))
        .style(crate::style::scrollbar(theme));
    crate::dialog::dialog(
        theme,
        column![
            ctx.look.dialog_head(tr("Message Log"), sent(Event::Close)),
            find,
            tabs,
            list,
        ]
        .spacing(12)
        .padding(24)
        .into(),
        680.0,
        sent(Event::Close),
    )
}

/// One message of the log: who, where and when, what it said before its
/// edits, and what it says or said as it went.
fn entry<'a>(ctx: Ctx<'a>, one: &'a Logged, place: String) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let when = yapfast_core::clock::calendar(
        one.at,
        yapfast_core::clock::now_ms() / 1000,
        ctx.layout.prefs.twelve_hour(),
    );
    let what = match (one.deleted, one.pinged) {
        (_, true) => tr("Ghost ping"),
        (true, _) => tr("Deleted"),
        (false, _) => tr("Edited"),
    };
    let red = theme.danger_text;
    let head = row![
        button(text(one.author.as_str()).size(15).font(MEDIUM))
            .padding(0)
            .on_press(sent(Event::Person(one.author_id.clone())))
            .style(controls::ink_style(theme.strong(), theme.strong())),
        text(place)
            .size(12)
            .color(theme.secondary)
            .wrapping(text::Wrapping::None),
        text(when).size(12).color(theme.muted).wrapping(text::Wrapping::None),
        container(text(what).size(12).font(MEDIUM).color(if one.deleted {
            red
        } else {
            theme.secondary
        }))
        .width(Length::Fill),
        ctx.look
            .icon_button(Icon::Copy, tr("Copy"), sent(Event::Copy(one.said.clone())))
            .size(24.0, 16)
            .ink(theme.secondary),
        ctx.look
            .icon_button(
                Icon::Reply,
                tr("Go There"),
                sent(Event::Jump(
                    one.guild.clone(),
                    one.channel.clone(),
                    one.id.clone()
                )),
            )
            .size(24.0, 16)
            .ink(theme.secondary),
        ctx.look
            .icon_button(
                Icon::Trash,
                tr("Forget"),
                sent(Event::Forget(one.channel.clone(), one.id.clone())),
            )
            .size(24.0, 16)
            .ink(theme.secondary),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let mut words = column![].spacing(2);
    for said in &one.before {
        words = words.push(text(said.as_str()).size(14).color(theme.muted));
    }
    if !one.said.is_empty() {
        words = words.push(
            text(one.said.as_str())
                .size(14)
                .color(if one.deleted { red } else { theme.text }),
        );
    }
    if one.files > 0 {
        words = words.push(
            text(i18n::trn("{n} file", "{n} files", one.files))
                .size(12)
                .color(theme.muted),
        );
    }
    let (ground, line) = (theme.surface_higher(), theme.border_subtle());
    container(column![head, words].spacing(6))
        .padding([10, 12])
        .width(Length::Fill)
        .style(move |_| crate::style::outlined(ground, line, 8.0))
        .into()
}
