//! The menus of places: a server's (from its name over the channels), a
//! channel's, a category's or a DM's (a right click on its row), built
//! from the core's `menu_choices`: Discord's wording, each row with its
//! icon, a line between groups, and Copy ID only with Developer Mode on.
//! Muting opens the times it mutes for (a click on the row itself
//! mutes until it's turned back on), notification settings their levels,
//! and a server's switches tick in place. The header's bell opens the open
//! channel's notification choices.

use iced::{Point, Task, widget::operation};
use yapfast_core::{
    application::{Action, ChannelAsk, Landing, MUTE_TIMES, MenuChoice, network_id, network_link},
    chat::{ChannelKind, MemberChange, Muting, NotificationChange, Notifications, NotifyLevel},
    i18n::{self, tr},
};

use crate::{
    app::{App, Message, NOBODY},
    controls::Check,
    menus::{Context, Menu, MenuAct, MenuRow},
    pictures::Icon,
};

/// Opens the menu of the place `id` at `at`: the server's header menu
/// when `header`.
pub fn open_place_menu(app: &mut App, id: &str, at: Point, header: bool) -> Task<Message> {
    let core = &app.client.app;
    let choices = if header {
        core.header_choices(id)
    } else {
        core.menu_choices(id)
    };
    place_menu(app, id, at, header, choices)
}

/// A thread's header's More, beside its channel or in full view: its
/// menu without Mark as read.
pub fn open_thread_more(app: &mut App, room: &str, at: Point) -> Task<Message> {
    let mut choices = app.client.app.thread_more_choices(room);
    if app
        .client
        .state()
        .aside
        .as_ref()
        .is_some_and(|aside| aside.room == room)
    {
        choices.insert(0, MenuChoice::ExpandThread);
    }
    if app
        .client
        .app
        .may(room, yapfast_core::chat::Permission::ReadHistory)
    {
        let at = choices
            .iter()
            .position(|choice| {
                matches!(
                    choice,
                    MenuChoice::CloseThread
                        | MenuChoice::ReopenThread
                        | MenuChoice::DeleteChannel
                        | MenuChoice::CopyLink
                )
            })
            .unwrap_or(choices.len());
        choices.splice(at..at, [MenuChoice::SearchThread, MenuChoice::ThreadPins]);
    }
    place_menu(app, room, at, false, choices)
}

fn place_menu(
    app: &mut App,
    id: &str,
    at: Point,
    header: bool,
    mut choices: Vec<MenuChoice>,
) -> Task<Message> {
    let core = &app.client.app;
    let state = &core.state;
    let server = state.servers.iter().any(|server| server.id == id);
    let folder = !server && state.is_folder(id);
    let thread = core.is_thread(id);
    let post = thread && core.is_forum_post(id);
    let category = !server && !folder && !thread && state.is_category(id);
    let voice = state.rooms.iter().any(|room| room.id == id && room.voice);
    // A DM with people in its call offers to join it rather than start one.
    let in_call = state
        .rooms
        .iter()
        .any(|room| room.id == id && !room.people.is_empty());
    // A conversation's and a server's menu starts with Mark as read,
    // greyed when there's nothing to read.
    let mut unread = !folder || state.folder_unread(id);
    if !header
        && !state.preview
        && (server || state.rooms.iter().any(|room| room.id == id))
        && !choices.contains(&MenuChoice::MarkRead)
    {
        choices.insert(0, MenuChoice::MarkRead);
        unread = false;
    }
    let developer = app.layout.developer_mode;
    let twelve = app.layout.prefs.twelve_hour();
    let server_notifications = if server {
        core.server_notifications(id)
    } else {
        None
    };
    // A channel's or category's own notification choices.
    let notify = (!server)
        .then(|| core.notifications(id))
        .flatten()
        .filter(|_| {
            thread || state.rooms.iter().any(|room| room.id == id && !room.direct) || category
        })
        .map(|settings| Notify {
            thread: if post {
                Some("post")
            } else if thread {
                Some("thread")
            } else {
                None
            },
            category,
            in_category: core.category_of(id).is_some(),
            settings,
        });
    let person = state
        .rooms
        .iter()
        .find(|room| room.id == id)
        .and_then(|room| room.person.as_deref());
    // How each of a folder's Discord servers notifies, in the rail's order.
    let folder_known: Vec<(String, Option<yapfast_core::chat::ServerNotifications>)> = if folder {
        core.folder_notifications(id)
            .map(|(server, known)| (server.to_owned(), known))
            .collect()
    } else {
        Vec::new()
    };
    // A folder's settings come after its servers, as in Discord's menu.
    let folder_settings = folder && choices.contains(&MenuChoice::FolderSettings);
    choices.retain(|choice| *choice != MenuChoice::FolderSettings);
    let direct = state.rooms.iter().find(|room| room.id == id && room.direct);
    let which = match direct {
        _ if server && header => Which::Header,
        _ if server => Which::Server,
        _ if folder => Which::Folder,
        _ if category => Which::Category,
        _ if thread => Which::Thread,
        _ if voice => Which::Voice,
        Some(room) if room.person.is_some() => Which::Dm,
        Some(_) => Which::Group,
        None => Which::Channel,
    };
    if which == Which::Voice
        && !choices.contains(&MenuChoice::ChannelMute)
        && core.notifications(id).is_some()
    {
        choices.push(MenuChoice::ChannelMute);
    }
    // Where it's listed, for who may change that.
    if matches!(which, Which::Channel | Which::Voice)
        && choices.contains(&MenuChoice::DeleteChannel)
    {
        choices.push(MenuChoice::MoveTo);
    }
    // Its place on the rail, among more than one.
    if which == Which::Server && state.discord_online && state.servers.len() > 1 {
        choices.push(MenuChoice::MoveTo);
    }
    if !state.preview {
        choices.retain(|choice| spot(which, *choice).is_some());
    }
    choices.sort_by_key(|choice| spot(which, *choice));
    let mut group = None;
    let mut rows: Vec<MenuRow> = choices
        .into_iter()
        .filter(|choice| developer || *choice != MenuChoice::CopyId)
        .map(|choice| {
            let label = match choice {
                MenuChoice::MarkRead if folder => tr("Mark Folder As Read"),
                MenuChoice::Invite if server => tr("Invite to Server"),
                MenuChoice::Invite if voice => tr("Invite to Voice"),
                MenuChoice::CreateChannel if server => tr("Create Channel"),
                MenuChoice::CreateChannel if voice => tr("Create Voice Channel"),
                MenuChoice::EditChannel if category => tr("Edit Category"),
                MenuChoice::DeleteChannel if category => tr("Delete Category"),
                MenuChoice::DeleteChannel if post => tr("Delete Post"),
                MenuChoice::DeleteChannel if thread => tr("Delete Thread"),
                MenuChoice::EditThread if post => tr("Edit Post"),
                MenuChoice::CloseThread if post => tr("Close Post"),
                MenuChoice::ReopenThread if post => tr("Reopen Post"),
                MenuChoice::JoinThread if post => tr("Follow Post"),
                MenuChoice::LeaveThread if post => tr("Unfollow Post"),
                MenuChoice::CopyId if thread => tr("Copy Thread ID"),
                MenuChoice::CopyId if server => tr("Copy Server ID"),
                MenuChoice::CopyId if folder => tr("Copy Folder ID"),
                MenuChoice::CopyId if category => tr("Copy Category ID"),
                MenuChoice::CopyId => tr("Copy Channel ID"),
                MenuChoice::MoveTo => tr("Move to..."),
                MenuChoice::Call if in_call => tr("Join Call"),
                MenuChoice::Mute if which == Which::Group => tr("Mute Conversation"),
                MenuChoice::Unmute if which == Which::Group => tr("Unmute Conversation"),
                choice => label(choice),
            };
            let starts = spot(which, choice).map(|(group, _)| group);
            let separated = group.replace(starts).is_some_and(|last| last != starts);
            let mut row = MenuRow {
                icon: leading(choice),
                check: if header {
                    Check::Hint(icon(choice))
                } else {
                    Check::None
                },
                danger: crate::person_menu::danger(choice),
                separated,
                disabled: choice == MenuChoice::MarkRead && !unread,
                ..MenuRow::plain(MenuAct::Place(choice), label)
            };
            match choice {
                MenuChoice::MuteServer => {
                    row.submenu =
                        mute_times(|muting| MenuAct::Notify(NotificationChange::Mute(muting)));
                    row.click = Some(MenuAct::Notify(NotificationChange::Mute(Muting::Always)));
                }
                MenuChoice::UnmuteServer => {
                    row.act = MenuAct::Notify(NotificationChange::Mute(Muting::Off));
                    row.subtitle = server_notifications
                        .and_then(|known| known.own.muted_until)
                        .map(|until| muted_until(until / 1000, twelve).into());
                }
                MenuChoice::ServerNotifications => {
                    // The dropdown's opens its dialog.
                    if let Some(known) = server_notifications.filter(|_| !header) {
                        let own = known.own;
                        row.subtitle = Some(level_name(own.level.unwrap_or(own.inherited)).into());
                        row.submenu = server_levels(&known);
                    }
                }
                MenuChoice::HideMuted => {
                    let hidden = server_notifications.is_some_and(|known| known.hide_muted);
                    row.act = MenuAct::Notify(NotificationChange::HideMuted(!hidden));
                    row.check = Check::Box(hidden);
                }
                MenuChoice::ShowAllChannels => {
                    row.act = MenuAct::ShowAll;
                    row.check = Check::Box(
                        server_notifications.is_some_and(|known| known.show_all == Some(true)),
                    );
                }
                MenuChoice::ChannelMute => {
                    if let Some(notify) = &notify {
                        row = MenuRow {
                            separated,
                            ..notify.mute_row(twelve)
                        };
                    }
                }
                MenuChoice::ChannelNotifications => {
                    if let Some(notify) = &notify {
                        let settings = notify.settings;
                        row.subtitle = (!thread).then(|| {
                            level_name(settings.level.unwrap_or(settings.inherited)).into()
                        });
                        row.submenu = notify.levels();
                    }
                }
                // A DM's, about its person.
                MenuChoice::Mute | MenuChoice::InviteToServer | MenuChoice::Apps => {
                    crate::person_menu::submenu(core, &mut row, choice, person, Some(id), None);
                }
                MenuChoice::Unmute => row.act = MenuAct::MuteDm(Muting::Off),
                // Its pages, each by its place in the list.
                MenuChoice::ServerSettings if !header => {
                    row.submenu = core
                        .settings_sections(id)
                        .into_iter()
                        .map(|section| {
                            MenuRow::plain(
                                MenuAct::SettingsPage(section),
                                crate::server_settings::section_name(section),
                            )
                        })
                        .collect();
                    row.click = Some(MenuAct::Place(MenuChoice::ServerSettings));
                }
                MenuChoice::MoveTo if !server => {
                    let around = core.category_of(id).unwrap_or_default();
                    let to = |category: String, label: String| MenuRow {
                        disabled: category == around,
                        ..MenuRow::plain(MenuAct::MoveChannel(false), label).key(category)
                    };
                    let mut categories = vec![to(String::new(), tr("Uncategorized").to_owned())];
                    for (at, (category, name)) in core.categories_around(id).into_iter().enumerate()
                    {
                        categories.push(MenuRow {
                            separated: at == 0,
                            ..to(category, name)
                        });
                    }
                    let (first, last) = core.ends_of_category(id);
                    row.submenu = vec![
                        MenuRow {
                            check: Check::Submenu,
                            side: categories,
                            ..MenuRow::plain(MenuAct::Event, tr("Category"))
                        },
                        MenuRow {
                            separated: true,
                            disabled: first,
                            ..MenuRow::plain(MenuAct::MoveChannel(true), tr("First in Category"))
                                .key(around.clone())
                        },
                        MenuRow {
                            disabled: last,
                            ..MenuRow::plain(MenuAct::MoveChannel(false), tr("Last in Category"))
                                .key(around)
                        },
                    ];
                }
                MenuChoice::MoveTo => {
                    let first = state.servers.first().is_some_and(|first| first.id == id);
                    let last = state.servers.last().is_some_and(|last| last.id == id);
                    row.submenu = vec![
                        MenuRow {
                            disabled: first,
                            ..MenuRow::plain(MenuAct::MoveServer(true), tr("First in List"))
                        },
                        MenuRow {
                            disabled: last,
                            ..MenuRow::plain(MenuAct::MoveServer(false), tr("Last in List"))
                        },
                    ];
                }
                // A folder's, for all its servers at once.
                MenuChoice::MuteFolder => {
                    row.submenu =
                        mute_times(|muting| MenuAct::Notify(NotificationChange::Mute(muting)));
                    row.click = Some(MenuAct::Notify(NotificationChange::Mute(Muting::Always)));
                }
                MenuChoice::UnmuteFolder => {
                    row.act = MenuAct::Notify(NotificationChange::Mute(Muting::Off));
                    row.subtitle = folder_muted_until(&folder_known)
                        .map(|until| muted_until(until / 1000, twelve).into());
                }
                MenuChoice::FolderNotifications => {
                    row.submenu = folder_levels(&folder_known);
                }
                _ => {}
            }
            if which == Which::Dm
                && let Some(name) = direct.map(|room| room.name.as_str())
            {
                match choice {
                    MenuChoice::Mute => {
                        row.label = i18n::fill(tr("Mute **@{}**"), &[&name]).into();
                    }
                    MenuChoice::Unmute => {
                        row.label = i18n::fill(tr("Unmute **@{}**"), &[&name]).into();
                    }
                    MenuChoice::AddNote => row.subtitle = Some(tr("Only visible to you").into()),
                    _ => {}
                }
            }
            row
        })
        .collect();
    // What only the window knows of: a category's fold.
    if category {
        let open = app
            .layout
            .collapsed
            .values()
            .all(|folds| !folds.contains(id));
        let at = usize::from(
            rows.first()
                .is_some_and(|row| row.act == MenuAct::Place(MenuChoice::MarkRead)),
        );
        rows.splice(
            at..at,
            [
                MenuRow {
                    separated: at > 0,
                    check: Check::Box(!open),
                    ..MenuRow::plain(MenuAct::Collapse(false), tr("Collapse Category"))
                },
                MenuRow::plain(MenuAct::Collapse(true), tr("Collapse All Categories")),
            ],
        );
        if let Some(after) = rows.get_mut(at + 2) {
            after.separated = true;
        }
    }
    if voice
        && let Some(at) = rows
            .iter()
            .position(|row| row.act == MenuAct::Place(MenuChoice::OpenChat))
    {
        rows.insert(
            at + 1,
            MenuRow {
                check: Check::Box(app.layout.voice.hidden_names.contains(id)),
                ..MenuRow::plain(MenuAct::HideNames, tr("Hide Names"))
            },
        );
    }
    if folder && !header {
        rows.extend(folder_rows(app, id, &folder_known, twelve, folder_settings));
    }
    // What the message log kept of a channel or DM, to forget.
    if let Some((_, channel)) = yapfast_core::discord::parse_room(id)
        && state.rooms.iter().any(|room| room.id == id)
        && yapfast_core::message_log::keeps(channel)
    {
        let row = MenuRow {
            danger: true,
            separated: true,
            ..MenuRow::plain(MenuAct::ClearLog, tr("Clear Message Log"))
        };
        // Before Copy ID, which stays last.
        let at = rows
            .iter()
            .position(|row| row.act == MenuAct::Place(MenuChoice::CopyId))
            .unwrap_or(rows.len());
        rows.insert(at, row);
    }

    if server && !state.preview {
        let extras = &app.layout.extras;
        if extras.on(crate::extras::SERVER_INFO) {
            rows.push(MenuRow {
                separated: true,
                ..MenuRow::plain(MenuAct::ServerInfo, tr("Server Info")).key(id)
            });
        }
        if extras.on(crate::extras::HIDE_SERVERS) {
            let hidden = extras.hidden_servers.contains(id);
            rows.push(MenuRow::plain(
                MenuAct::HideServer(!hidden),
                if hidden { tr("Unhide Server") } else { tr("Hide Server") },
            )
            .key(id));
        }
    }
    // The rows plugins add to a place's menu, after its own.
    #[cfg(feature = "plugins")]
    if !rows.is_empty()
        && let Some(overrides) = app.plugin_ui.clone()
    {
        use yapfast_core::plugins::ui::{NetworkName, Subject, Target};
        let room = state.rooms.iter().find(|room| room.id == id);
        let granted = crate::plugins_ui::granted(app, id);
        let target = if folder {
            Target::Folder
        } else if category {
            Target::Category
        } else if server {
            if header {
                Target::ServerHeader
            } else {
                Target::Server
            }
        } else if room.is_some_and(|room| room.direct && room.person.is_some()) {
            Target::Dm
        } else if room.is_some_and(|room| room.direct) {
            Target::GroupDm
        } else if room.is_some_and(|room| room.parent.is_some()) {
            Target::Thread
        } else {
            Target::Channel
        };
        let subject = Subject {
            network: match room.map(|room| room.network) {
                Some(yapfast_core::network::Network::Discord) => NetworkName::Discord,
                _ => NetworkName::Matrix,
            },
            own: false,
            // One-to-one, as `when.dm` says: a group DM's menu is `group_dm`.
            dm: room.is_some_and(|room| room.direct && room.person.is_some()),
            has_attachment: false,
            has_embeds: false,
            voice: room.is_some_and(|room| room.voice),
            is_bot: false,
            roles: &[],
            granted: &granted,
        };
        crate::plugins_ui::edit_rows(&overrides, target, &subject, &mut rows);
        // A server as `servers.list` and `room_selected` name it, the bare
        // guild, rather than the rail's own `discord:<guild>`.
        let target_id = match target {
            Target::Server | Target::ServerHeader => yapfast_plugin_api::shapes::server(id),
            _ => id,
        };
        rows.extend(crate::plugins_ui::rows(
            &overrides, target, &subject, target_id,
        ));
    }
    // A server's menu, and a DM's, end with Plugins: the plugins that are on
    // fold open under it, each turned on or off there (any DM's turns it for
    // every DM).
    // It's there in a preview too, whose server menus have nothing else.
    #[cfg(feature = "plugins")]
    if !header
        && (server || state.rooms.iter().any(|room| room.id == id && room.direct))
        && let Some(place) = crate::menus::plugins_place(id)
    {
        let here = core.plugins_in_place(&place);
        if !here.is_empty() {
            let on = here.iter().filter(|(_, _, on)| *on).count();
            rows.push(MenuRow {
                icon: Some(Icon::Plugins),
                separated: !rows.is_empty(),
                subtitle: Some(
                    if server {
                        format!("{on} of {} on in this server", here.len())
                    } else {
                        format!("{on} of {} on in DMs", here.len())
                    }
                    .into(),
                ),
                check: Check::Fold(false),
                ..MenuRow::plain(
                    MenuAct::PluginsHere,
                    if server { "Plugins" } else { "Plugins in DMs" },
                )
                .key(place)
            });
        }
    }
    if rows.is_empty() {
        return Task::none();
    }
    app.win.menu = Some(Menu {
        place: Some(id.to_owned()),
        header,
        ..Menu::new(at, rows).width(if header {
            crate::menus::HEADER_WIDTH
        } else {
            crate::menus::FIELD_WIDTH
        })
    });
    operation::focus(NOBODY)
}

/// The header's bell: the open channel's mute and levels, under the
/// button.
pub fn open_bell(app: &mut App, at: Point) -> Task<Message> {
    let Some(room) = app.client.app.state.selected.clone() else {
        return Task::none();
    };
    open_bell_for(app, room, at)
}

/// A channel's mute and levels at `at`, as the header's bell and the
/// inbox's Notification Settings open them.
pub fn open_bell_for(app: &mut App, room: String, at: Point) -> Task<Message> {
    let core = &app.client.app;
    let Some(settings) = core.notifications(&room) else {
        return Task::none();
    };
    let notify = Notify {
        thread: None,
        category: false,
        in_category: core.category_of(&room).is_some(),
        settings,
    };
    let mut rows = vec![notify.mute_row(app.layout.prefs.twelve_hour())];
    let mut levels = notify.levels();
    if let Some(first) = levels.first_mut() {
        first.separated = true;
    }
    rows.extend(levels);
    let menu = Menu {
        place: Some(room),
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    };
    let across = menu.across();
    app.win.menu = Some(Menu {
        at: Point::new(at.x - across, at.y),
        ..menu
    });
    operation::focus(NOBODY)
}

/// The server's scheduled events, under its events row: each one's name,
/// with when it starts (or "Happening now") and where under it; "No
/// upcoming events", greyed, for a server with none, as Discord's opens
/// all the same.
pub fn open_events_menu(app: &mut App, server: &str, at: Point) -> Task<Message> {
    let twelve = app.layout.prefs.twelve_hour();
    let mut rows: Vec<MenuRow> = app
        .client
        .state()
        .servers
        .iter()
        .find(|found| found.id == server)
        .into_iter()
        .flat_map(|server| &server.events)
        .map(|event| {
            let when = match u64::try_from(event.start) {
                Ok(_) if event.active => tr("Happening now").to_owned(),
                Ok(start) => until(start, twelve),
                Err(_) => String::new(),
            };
            let subtitle = match &event.location {
                Some(place) if !when.is_empty() => format!("{when} · {place}"),
                Some(place) => place.clone(),
                None => when,
            };
            MenuRow {
                subtitle: (!subtitle.is_empty()).then(|| subtitle.into()),
                ..MenuRow::plain(MenuAct::Event, event.name.clone())
            }
        })
        .collect();
    if rows.is_empty() {
        rows.push(MenuRow {
            disabled: true,
            ..MenuRow::plain(MenuAct::Event, tr("No upcoming events"))
        });
    }
    app.win.menu = Some(Menu {
        place: Some(server.to_owned()),
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    });
    operation::focus(NOBODY)
}

/// A place's menu row was chosen.
pub fn choose_place(app: &mut App, place: String, choice: MenuChoice) -> Task<Message> {
    // The header's server's boosts, which its dialog shows.
    if choice == MenuChoice::ServerBoost {
        return crate::sidebar::update(app, crate::sidebar::Event::Boosts(true));
    }
    if matches!(
        choice,
        MenuChoice::ExpandThread | MenuChoice::SearchThread | MenuChoice::ThreadPins
    ) {
        if app.client.state().selected.as_deref() != Some(&place) {
            if !app
                .client
                .state()
                .aside
                .as_ref()
                .is_some_and(|aside| aside.room == place)
            {
                return Task::none();
            }
            app.client.dispatch(Action::ExpandAside);
        }
        let followup = match choice {
            MenuChoice::SearchThread => crate::search::focus(app, true),
            MenuChoice::ThreadPins if !crate::header_popovers::pins_open(app.client.state()) => {
                crate::header_popovers::popover_event(app, crate::header_popovers::Event::Pins)
            }
            _ => Task::none(),
        };
        return Task::batch([app.sync(), followup]);
    }
    let action = match choice {
        MenuChoice::AddFavorite | MenuChoice::RemoveFavorite => Action::FavoriteChannel {
            room: place,
            favorite: choice == MenuChoice::AddFavorite,
        },
        MenuChoice::MarkRead => Action::MarkRead(place),
        MenuChoice::JoinVoice => Action::RequestJoinVoice(place),
        MenuChoice::OpenChat => Action::OpenChat(place),
        MenuChoice::Profile => Action::ShowDmProfile(place),
        MenuChoice::Call => Action::RequestJoinVoice(place),
        MenuChoice::Pin | MenuChoice::Unpin => Action::Pin {
            room: place,
            pinned: choice == MenuChoice::Pin,
        },
        MenuChoice::CloseDm => Action::CloseDm(place),
        MenuChoice::LeaveGroup => Action::AskLeaveGroup(place),
        MenuChoice::EditGroup => Action::OpenGroupEdit(place),
        MenuChoice::EditServerProfile => Action::EditServerProfile(place),
        MenuChoice::ServerPrivacy => Action::OpenServerPrivacy(place),
        MenuChoice::ServerSettings => Action::OpenServerSettings(place),
        MenuChoice::EditChannel => Action::OpenChannelSettings(place),
        MenuChoice::Invite => Action::OpenInvite(place),
        MenuChoice::PinChannel | MenuChoice::UnpinChannel => Action::PinChannel {
            room: place,
            pinned: choice == MenuChoice::PinChannel,
        },
        MenuChoice::AddToChannelList | MenuChoice::RemoveFromChannelList => Action::FollowChannel {
            room: place,
            follow: choice == MenuChoice::AddToChannelList,
        },
        // The channel's category goes, with every channel it lists.
        MenuChoice::UnfollowCategory => {
            let Some(category) = app.client.app.category_of(&place) else {
                return Task::none();
            };
            Action::FollowChannel {
                room: category,
                follow: false,
            }
        }
        MenuChoice::CreateChannel => Action::NewChannel {
            place,
            kind: ChannelKind::Text,
        },
        MenuChoice::CreateCategory => Action::NewChannel {
            place,
            kind: ChannelKind::Category,
        },
        MenuChoice::DuplicateChannel => Action::AskChannel(ChannelAsk::Duplicate(place)),
        MenuChoice::DeleteChannel => Action::AskChannel(ChannelAsk::Delete(place)),
        MenuChoice::EditThread => Action::AskChannel(ChannelAsk::EditThread(place)),
        MenuChoice::EditThreadTags => Action::AskChannel(ChannelAsk::EditThreadTags(place)),
        MenuChoice::CloseThread | MenuChoice::ReopenThread => {
            Action::AskChannel(ChannelAsk::ArchiveThread {
                room: place,
                archived: choice == MenuChoice::CloseThread,
            })
        }
        MenuChoice::LeaveServer => Action::AskLeaveServer(place),
        MenuChoice::FolderSettings => Action::OpenFolderSettings(place),
        MenuChoice::JoinThread | MenuChoice::LeaveThread => Action::JoinThread {
            room: place,
            join: choice == MenuChoice::JoinThread,
            location: "Context Menu",
        },
        MenuChoice::CopyLink => return iced::clipboard::write(network_link(&place)),
        MenuChoice::CopyId => return iced::clipboard::write(network_id(&place).to_owned()),
        // The rest of a DM's are about its person, as their own menu.
        choice => {
            let person = app
                .client
                .state()
                .rooms
                .iter()
                .find(|room| room.id == place)
                .and_then(|room| room.person.clone());
            return match person {
                Some(user) => crate::person_menu::choose_person(
                    app,
                    user,
                    crate::person_menu::CONTEXT_MENU,
                    choice,
                    None,
                ),
                None => Task::none(),
            };
        }
    };
    app.client.dispatch(action);
    crate::person_menu::keep_pins(app);
    app.sync()
}

/// What a submenu's row, or a row that carries what it's about, does:
/// `ticked` is a checkbox's new state.
pub fn sub_act(
    app: &mut App,
    menu: &Context,
    row: &MenuRow,
    ticked: Option<bool>,
) -> Task<Message> {
    let core = &app.client.app;
    let state = &core.state;
    let place = menu.place.clone().unwrap_or_default();
    // A conversation's menu is about it and its person; someone's
    // about them and their DM.
    let listed = state.rooms.iter().find(|room| room.id == place);
    let (room, user) = match (&menu.voice, listed) {
        (Some((_, user)), _) => (None, Some(user.clone())),
        (None, Some(listed)) => (Some(place.clone()), listed.person.clone()),
        (None, None) => {
            let dm = state
                .rooms
                .iter()
                .find(|room| room.direct && room.person.as_deref() == Some(place.as_str()))
                .map(|room| room.id.clone());
            (dm, Some(place.clone()))
        }
    };
    // A member's choices act in the server of the channel they're in,
    // or of the settings listing them.
    let member_place = |user: &str| match &menu.voice {
        Some((room, _)) => Some(room.clone()),
        None => core
            .member_place(user)
            .map(str::to_owned)
            .or_else(|| state.selected.clone()),
    };
    match row.act {
        MenuAct::Collapse(false) => {
            return crate::sidebar::update(app, crate::sidebar::Event::Toggle(place));
        }
        MenuAct::Collapse(true) => return crate::sidebar::fold_all(app),
        MenuAct::HideNames => {
            let hidden = &mut app.layout.voice.hidden_names;
            if ticked.unwrap_or(true) {
                hidden.insert(place);
            } else {
                hidden.remove(&place);
            }
            crate::layout::store(app.client.root(), "hidden_names", &*hidden);
            return app.sync();
        }
        _ => {}
    }
    if let MenuAct::SettingsPage(section) = row.act {
        app.client.dispatch(Action::OpenServerSettings(place));
        app.client.dispatch(Action::ServerSettingsSection(section));
        return app.sync();
    }
    let action = match row.act {
        MenuAct::Notify(change) => {
            // A switch says what it's turned to now.
            let change = match (change, ticked) {
                (NotificationChange::HideMuted(_), Some(on)) => NotificationChange::HideMuted(on),
                (NotificationChange::SuppressEveryone(_), Some(on)) => {
                    NotificationChange::SuppressEveryone(on)
                }
                (NotificationChange::SuppressRoles(_), Some(on)) => {
                    NotificationChange::SuppressRoles(on)
                }
                (change, _) => change,
            };
            Some(Action::ChangeNotifications { place, change })
        }
        // A folder's server's own, by the server in the row's key.
        MenuAct::NotifyServer(change) => {
            let change = match (change, ticked) {
                (NotificationChange::SuppressEveryone(_), Some(on)) => {
                    NotificationChange::SuppressEveryone(on)
                }
                (NotificationChange::SuppressRoles(_), Some(on)) => {
                    NotificationChange::SuppressRoles(on)
                }
                (change, _) => change,
            };
            Some(Action::ChangeNotifications {
                place: row.key.clone(),
                change,
            })
        }
        // A DM's own menu, or its person's.
        MenuAct::MuteDm(muting) => room.map(|room| Action::MuteDm { room, muting }),
        MenuAct::MoveServer(first) => {
            let end = if first {
                state.servers.first()
            } else {
                state.servers.last()
            };
            end.map(|end| Action::FileServer {
                server: place.clone(),
                target: end.id.clone(),
                before: Some(first),
            })
        }
        MenuAct::MoveChannel(first) => {
            let category = (!row.key.is_empty()).then(|| row.key.clone());
            Some(Action::MoveChannel {
                room: place.clone(),
                landing: if first {
                    Landing::First(category)
                } else {
                    Landing::Last(category)
                },
            })
        }
        MenuAct::ShowAll => Some(Action::ShowAllChannels {
            server: place,
            show: ticked.unwrap_or(true),
        }),
        MenuAct::Role => user.as_deref().and_then(|user| {
            Some(Action::ChangeMember {
                place: member_place(user)?,
                user: user.to_owned(),
                change: MemberChange::Role {
                    role: row.key.clone(),
                    add: ticked.unwrap_or(true),
                },
            })
        }),
        MenuAct::InviteTo => user.map(|user| Action::InviteToServer {
            user,
            server: row.key.clone(),
        }),
        // On a message, by its item; on someone, by their id.
        MenuAct::App => menu
            .item
            .clone()
            .or(user)
            .map(|target| Action::RunAppCommand {
                command: row.key.clone(),
                target: Some(target),
            }),
        // This account moves by joining there.
        MenuAct::MoveTo => menu
            .voice
            .as_ref()
            .and_then(|(room, user)| core.move_to(room, user, &row.key)),
        _ => None,
    };
    match action {
        Some(action) => {
            app.client.dispatch(action);
            app.sync()
        }
        None => Task::none(),
    }
}

/// A Discord channel's or category's notification choices, which its
/// menu and the header's bell build alike.
struct Notify {
    thread: Option<&'static str>,
    category: bool,
    /// A channel listed under a category, whose default is the category's.
    in_category: bool,
    settings: Notifications,
}

impl Notify {
    /// The mute row's text: whole, for a language that puts the kind
    /// elsewhere in it.
    fn mute_label(&self) -> &'static str {
        match (self.settings.muted, self.thread, self.category) {
            (false, Some("post"), _) => tr("Mute Post"),
            (false, Some(_), _) => tr("Mute Thread"),
            (false, None, false) => tr("Mute Channel"),
            (false, None, true) => tr("Mute Category"),
            (true, Some("post"), _) => tr("Unmute Post"),
            (true, Some(_), _) => tr("Unmute Thread"),
            (true, None, false) => tr("Unmute Channel"),
            (true, None, true) => tr("Unmute Category"),
        }
    }

    /// Mute for a time, in a submenu (a click on the row itself mutes
    /// until it's turned back on), or while muted, unmute, saying till
    /// when.
    fn mute_row(&self, twelve: bool) -> MenuRow {
        let muted = self.settings.muted;
        let label = self.mute_label();
        let mut row = MenuRow {
            subtitle: self
                .settings
                .muted_until
                .map(|until| muted_until(until / 1000, twelve).into()),
            ..MenuRow::plain(
                MenuAct::Notify(NotificationChange::Mute(Muting::Off)),
                label,
            )
        };
        if !muted {
            row.submenu = mute_times(|muting| MenuAct::Notify(NotificationChange::Mute(muting)));
            row.click = Some(MenuAct::Notify(NotificationChange::Mute(Muting::Always)));
        }
        row
    }

    /// The levels, the one chosen checked; following the category's or the
    /// server's says which that is.
    fn levels(&self) -> Vec<MenuRow> {
        [
            None,
            Some(NotifyLevel::All),
            Some(NotifyLevel::Mentions),
            Some(NotifyLevel::Nothing),
        ]
        .into_iter()
        .map(|level| {
            let label = match level {
                None if self.thread.is_some() => tr("Use Channel Default"),
                None if self.in_category => tr("Use Category Default"),
                None => tr("Use Server Default"),
                Some(level) => level_name(level),
            };
            MenuRow {
                subtitle: level
                    .is_none()
                    .then(|| level_name(self.settings.inherited).into()),
                check: Check::Radio(self.settings.level == level),
                ..MenuRow::plain(MenuAct::Notify(NotificationChange::Level(level)), label)
            }
        })
        .collect()
    }
}

/// The levels a server's notification submenu offers, the one that
/// applies checked, then its switches.
fn server_levels(known: &yapfast_core::chat::ServerNotifications) -> Vec<MenuRow> {
    let current = known.own.level.unwrap_or(known.own.inherited);
    let mut rows: Vec<MenuRow> = [
        NotifyLevel::All,
        NotifyLevel::Mentions,
        NotifyLevel::Nothing,
    ]
    .into_iter()
    .map(|level| MenuRow {
        check: Check::Radio(level == current),
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::Level(Some(level))),
            level_name(level),
        )
    })
    .collect();
    rows.push(MenuRow {
        separated: true,
        check: Check::Box(known.suppress_everyone),
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::SuppressEveryone(
                !known.suppress_everyone,
            )),
            tr("Suppress **@everyone** and **@here**"),
        )
    });
    rows.push(MenuRow {
        check: Check::Box(known.suppress_roles),
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::SuppressRoles(!known.suppress_roles)),
            tr("Suppress All Role @mentions"),
        )
    });
    rows
}

/// A folder's notification levels and switches, for all its servers: a
/// level checked when they all have it, a switch ticked when they all have
/// it on, which turns it on for all of them, or off when it was.
fn folder_levels(
    known: &[(String, Option<yapfast_core::chat::ServerNotifications>)],
) -> Vec<MenuRow> {
    let known: Vec<_> = known.iter().filter_map(|(_, known)| *known).collect();
    let shared = |level: NotifyLevel| {
        !known.is_empty()
            && known
                .iter()
                .all(|known| known.own.level.unwrap_or(known.own.inherited) == level)
    };
    let mut rows: Vec<MenuRow> = [
        NotifyLevel::All,
        NotifyLevel::Mentions,
        NotifyLevel::Nothing,
    ]
    .into_iter()
    .map(|level| MenuRow {
        check: Check::Radio(shared(level)),
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::Level(Some(level))),
            level_name(level),
        )
    })
    .collect();
    let everyone = !known.is_empty() && known.iter().all(|known| known.suppress_everyone);
    let roles = !known.is_empty() && known.iter().all(|known| known.suppress_roles);
    rows.push(MenuRow {
        separated: true,
        check: Check::Box(everyone),
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::SuppressEveryone(!everyone)),
            tr("Suppress **@everyone** and **@here**"),
        )
    });
    rows.push(MenuRow {
        check: Check::Box(roles),
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::SuppressRoles(!roles)),
            tr("Suppress All Role @mentions"),
        )
    });
    rows
}

/// When the last of a folder's timed mutes ends, if every server is muted
/// for a time; none while one is muted for good.
fn folder_muted_until(
    known: &[(String, Option<yapfast_core::chat::ServerNotifications>)],
) -> Option<u64> {
    known
        .iter()
        .map(|(_, known)| known.and_then(|known| known.own.muted_until))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()
}

/// A folder's menu's last rows: Servers, a list of its servers beside the
/// menu, each saying how it notifies, which a click opens; Folder settings,
/// while Discord is connected; and Close all folders while one is open, as
/// in Discord.
fn folder_rows(
    app: &App,
    folder: &str,
    known: &[(String, Option<yapfast_core::chat::ServerNotifications>)],
    twelve: bool,
    settings: bool,
) -> Vec<MenuRow> {
    let state = app.client.state();
    let servers: Vec<MenuRow> = state
        .folder_servers(folder)
        .map(|server| {
            let notifies = known
                .iter()
                .find(|(id, _)| *id == server.id)
                .and_then(|(_, known)| *known)
                .map(|known| {
                    let own = known.own;
                    if own.muted {
                        own.muted_until.map_or_else(
                            || tr("Muted").to_owned(),
                            |until| muted_until(until / 1000, twelve),
                        )
                    } else {
                        level_name(own.level.unwrap_or(own.inherited)).to_owned()
                    }
                });
            let own = known
                .iter()
                .find(|(id, _)| *id == server.id)
                .and_then(|(_, known)| *known);
            MenuRow {
                subtitle: notifies.map(Into::into),
                side: own
                    .map(|own| server_choices(&server.id, &own, twelve))
                    .unwrap_or_default(),
                ..MenuRow::plain(MenuAct::GoServer, server.name.clone()).key(server.id.clone())
            }
        })
        .collect();
    let mut rows = Vec::new();
    if !servers.is_empty() {
        let count = servers.len();
        rows.push(MenuRow {
            separated: true,
            subtitle: Some(
                if count == 1 {
                    "1 server".to_owned()
                } else {
                    format!("{count} servers")
                }
                .into(),
            ),
            submenu: servers,
            ..MenuRow::plain(MenuAct::Event, tr("Servers"))
        });
    }
    if settings {
        rows.push(MenuRow {
            separated: rows.is_empty(),
            ..MenuRow::plain(
                MenuAct::Place(MenuChoice::FolderSettings),
                tr("Folder Settings"),
            )
        });
    }
    if !crate::sidebar::tree::folders_shown(app).is_empty() {
        rows.push(MenuRow {
            separated: rows.is_empty(),
            ..MenuRow::plain(MenuAct::CloseFolders, tr("Close All Folders"))
        });
    }
    rows
}

/// A folder's server's own choices, which a right click on it in the
/// folder's Servers list opens beside it, as its own menu has them in one
/// list: mute for each time (or Unmute server while it's muted, saying
/// till when), its levels and its two switches. Each changes that server
/// alone, by its id in the rows' keys.
fn server_choices(
    server: &str,
    known: &yapfast_core::chat::ServerNotifications,
    twelve: bool,
) -> Vec<MenuRow> {
    let own = known.own;
    let mut rows: Vec<MenuRow> = if own.muted {
        vec![MenuRow {
            subtitle: own
                .muted_until
                .map(|until| muted_until(until / 1000, twelve).into()),
            ..MenuRow::plain(
                MenuAct::NotifyServer(NotificationChange::Mute(Muting::Off)),
                tr("Unmute Server"),
            )
        }]
    } else {
        mute_times(|muting| MenuAct::NotifyServer(NotificationChange::Mute(muting)))
    };
    let current = own.level.unwrap_or(own.inherited);
    for (at, level) in [
        NotifyLevel::All,
        NotifyLevel::Mentions,
        NotifyLevel::Nothing,
    ]
    .into_iter()
    .enumerate()
    {
        rows.push(MenuRow {
            separated: at == 0,
            check: Check::Radio(level == current),
            ..MenuRow::plain(
                MenuAct::NotifyServer(NotificationChange::Level(Some(level))),
                level_name(level),
            )
        });
    }
    rows.push(MenuRow {
        separated: true,
        check: Check::Box(known.suppress_everyone),
        ..MenuRow::plain(
            MenuAct::NotifyServer(NotificationChange::SuppressEveryone(
                !known.suppress_everyone,
            )),
            tr("Suppress **@everyone** and **@here**"),
        )
    });
    rows.push(MenuRow {
        check: Check::Box(known.suppress_roles),
        ..MenuRow::plain(
            MenuAct::NotifyServer(NotificationChange::SuppressRoles(!known.suppress_roles)),
            tr("Suppress All Role @mentions"),
        )
    });
    rows.into_iter()
        .map(|row| row.key(server.to_owned()))
        .collect()
}

/// What a level is called, as Discord's client words it.
fn level_name(level: NotifyLevel) -> &'static str {
    match level {
        NotifyLevel::All => tr("All Messages"),
        NotifyLevel::Mentions => tr("Only **@mentions**"),
        NotifyLevel::Nothing => tr("Nothing"),
    }
}

/// How long a mute lasts, as its submenu offers: each time, as `act` makes
/// it.
pub fn mute_times(act: fn(Muting) -> MenuAct) -> Vec<MenuRow> {
    MUTE_TIMES
        .into_iter()
        .map(|muting| {
            let label: String = match muting {
                Muting::Minutes(15) => tr("For 15 Minutes").into(),
                Muting::Minutes(60) => tr("For 1 Hour").into(),
                Muting::Minutes(minutes) if minutes % 60 == 0 => {
                    i18n::fill(tr("For {} Hours"), &[&(minutes / 60)])
                }
                Muting::Minutes(minutes) => i18n::fill(tr("For {} Minutes"), &[&minutes]),
                Muting::Always | Muting::Off => tr("Until I turn it back on").into(),
            };
            MenuRow::plain(act(muting), label)
        })
        .collect()
}

/// When a mute ends, as its Unmute row says it.
fn muted_until(seconds: u64, twelve_hour: bool) -> String {
    i18n::fill(tr("Muted until {}"), &[&until(seconds, twelve_hour)])
}

/// When something ends, a Unix time: the time today, or the day too.
pub fn until(seconds: u64, twelve_hour: bool) -> String {
    use yapfast_core::clock;
    let now = clock::now_ms() / 1000;
    let time = clock::time_on(seconds, twelve_hour);
    let on = clock::day(seconds);
    if on == clock::day(now) {
        time
    } else {
        format!("{on}, {time}")
    }
}

/// Which of Discord's menus a menu is, for what it offers and where.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    /// A server's, from the rail, and its header's dropdown.
    Server,
    Header,
    Folder,
    Channel,
    Voice,
    Category,
    Thread,
    /// A DM's and a group DM's, from the list.
    Dm,
    Group,
    /// Someone's, wherever they're shown.
    Person,
}

/// Where a menu of Discord's has a choice: its group, between lines, and its
/// place in it; none for a choice that menu doesn't have.
pub fn spot(which: Which, choice: MenuChoice) -> Option<(u8, u8)> {
    use MenuChoice as C;
    Some(match (which, choice) {
        (Which::Header, C::ServerBoost) => (0, 0),
        (Which::Header, C::Invite) => (1, 0),
        (Which::Header, C::ServerSettings) => (1, 1),
        (Which::Header, C::CreateChannel) => (1, 2),
        (Which::Header, C::CreateCategory) => (1, 3),
        (Which::Header, C::ShowAllChannels) => (2, 0),
        (Which::Header, C::ServerNotifications) => (2, 1),
        (Which::Header, C::ServerPrivacy) => (2, 2),
        (Which::Header, C::EditServerProfile) => (3, 0),
        (Which::Header, C::HideMuted) => (3, 1),
        (Which::Header, C::LeaveServer) => (4, 0),

        (Which::Server, C::MarkRead) => (0, 0),
        (Which::Server, C::Invite) => (1, 0),
        (Which::Server, C::MuteServer | C::UnmuteServer) => (2, 0),
        (Which::Server, C::ServerNotifications) => (2, 1),
        (Which::Server, C::HideMuted) => (2, 2),
        (Which::Server, C::ShowAllChannels) => (2, 3),
        (Which::Server, C::ServerSettings) => (3, 0),
        (Which::Server, C::ServerPrivacy) => (3, 1),
        (Which::Server, C::EditServerProfile) => (3, 2),
        (Which::Server, C::CreateChannel) => (4, 0),
        (Which::Server, C::CreateCategory) => (4, 1),
        (Which::Server, C::MoveTo) => (5, 0),
        (Which::Server, C::LeaveServer) => (6, 0),

        (Which::Folder, C::MarkRead) => (0, 0),
        (Which::Folder, C::MuteFolder | C::UnmuteFolder) => (1, 0),
        (Which::Folder, C::FolderNotifications) => (1, 1),
        (Which::Folder, C::FolderSettings) => (2, 0),

        (Which::Voice, C::ChannelNotifications) => return None,
        (Which::Channel | Which::Voice | Which::Category | Which::Thread, choice) => match choice {
            C::MarkRead => (0, 0),
            C::AddFavorite | C::RemoveFavorite => (1, 0),
            C::Invite => (2, 0),
            C::PinChannel | C::UnpinChannel => (2, 1),
            C::AddToChannelList | C::RemoveFromChannelList | C::UnfollowCategory => (2, 2),
            C::CopyLink => (2, 3),
            C::OpenChat => (3, 0),
            C::ChannelMute => (4, 0),
            C::ChannelNotifications => (4, 1),
            C::MoveTo => (5, 0),
            C::ExpandThread => (5, 1),
            C::SearchThread => (5, 2),
            C::ThreadPins => (5, 3),
            C::JoinThread | C::LeaveThread => (6, 0),
            C::EditChannel | C::EditThread => (6, 1),
            C::EditThreadTags => (6, 2),
            C::CloseThread | C::ReopenThread => (6, 3),
            C::DuplicateChannel => (6, 4),
            C::CreateChannel => (6, 5),
            C::DeleteChannel => (6, 6),
            C::CopyId => (7, 0),
            _ => return None,
        },

        (Which::Dm | Which::Group, C::MarkRead) => (0, 0),
        (Which::Dm | Which::Group, C::Pin | C::Unpin) => (1, 0),
        (Which::Dm | Which::Group, C::AddFavorite | C::RemoveFavorite) => (1, 1),
        (Which::Group, C::EditGroup) => (2, 0),
        (Which::Dm | Which::Group, C::Mute | C::Unmute) => (4, 0),
        (Which::Group, C::LeaveGroup) => (5, 0),
        (Which::Dm, C::CloseDm) => (2, 9),

        (Which::Dm | Which::Person, choice) => match choice {
            C::AddFavorite | C::RemoveFavorite => (1, 1),
            C::Profile => (2, 0),
            C::Mention => (2, 1),
            C::Message => (2, 2),
            C::Call => (2, 3),
            C::AddNote => (2, 4),
            C::AddNickname | C::EditNickname => (2, 5),
            C::LocalMute | C::SelfMute => (3, 0),
            C::SelfDeafen => (3, 1),
            C::SoundboardMute => (3, 2),
            C::DisableVideo => (3, 3),
            C::ServerNickname | C::EditServerProfile => (3, 4),
            C::Apps => (3, 5),
            C::InviteToServer => (3, 6),
            C::AddFriend | C::AcceptFriend | C::CancelFriendRequest | C::Unfriend => (3, 7),
            C::Ignore | C::Unignore => (3, 8),
            C::Block | C::Unblock => (3, 9),
            C::RemoveFromGroup => (4, 0),
            C::TransferGroupOwnership => (4, 1),
            C::Roles => (5, 0),
            C::MoveTo => (5, 1),
            C::TransferOwnership => (6, 0),
            C::ServerMute => (6, 1),
            C::ServerDeafen => (6, 2),
            C::Disconnect => (6, 3),
            C::Timeout | C::RemoveTimeout => (6, 4),
            C::Kick => (6, 5),
            C::Ban => (6, 6),
            C::CopyId => (7, 0),
            _ => return None,
        },
        (_, C::CopyId) => (9, 0),
        _ => return None,
    })
}

/// The icon a choice has before its words, which few of Discord's do.
pub fn leading(choice: MenuChoice) -> Option<Icon> {
    match choice {
        MenuChoice::Pin | MenuChoice::Unpin => Some(Icon::Pin),
        MenuChoice::AddFavorite | MenuChoice::RemoveFavorite => Some(Icon::StarFilled),
        _ => None,
    }
}

/// A choice's icon, where a menu shows them.
pub fn icon(choice: MenuChoice) -> Icon {
    use MenuChoice as C;
    match choice {
        C::AddFavorite | C::RemoveFavorite => Icon::Star,
        C::MarkRead => Icon::Check,
        C::JoinVoice | C::Call => Icon::Phone,
        C::OpenChat => Icon::ForumPost,
        C::Profile => Icon::User,
        C::Message => Icon::Dm,
        C::AddFriend | C::AcceptFriend => Icon::UserPlus,
        C::InviteToServer | C::Invite => Icon::GroupPlus,
        C::CancelFriendRequest | C::CloseDm => Icon::X,
        C::Pin | C::PinChannel => Icon::Pin,
        C::Unpin | C::UnpinChannel => Icon::PinOff,
        C::AddNote => Icon::StickyNote,
        C::AddNickname | C::EditNickname | C::AddLocalNickname | C::EditLocalNickname => {
            Icon::UserPen
        }
        C::LeaveGroup | C::LeaveServer | C::LeaveThread => Icon::LogOut,
        C::Apps => Icon::Slash,
        C::ServerSettings | C::FolderSettings => Icon::Settings,
        C::ServerBoost => Icon::Gem,
        C::Unfriend => Icon::UserMinus,
        C::Ignore | C::Unignore | C::HideMuted | C::RemoveFromChannelList | C::UnfollowCategory => {
            Icon::EyeOff
        }
        C::ShowAllChannels | C::AddToChannelList => Icon::Eye,
        C::Block | C::Unblock => Icon::Ban,
        C::Mute | C::ChannelMute | C::MuteServer | C::MuteFolder => Icon::BellOff,
        C::Unmute
        | C::ChannelNotifications
        | C::UnmuteServer
        | C::ServerNotifications
        | C::UnmuteFolder
        | C::FolderNotifications => Icon::Bell,
        C::CopyLink => Icon::Copy,
        C::CopyId => Icon::Id,
        C::Mention => Icon::AtSign,
        C::ServerPrivacy => Icon::Shield,
        C::ServerNickname | C::EditChannel | C::EditServerProfile | C::EditGroup => Icon::Pencil,
        C::Roles => Icon::Shield,
        C::Timeout | C::RemoveTimeout => Icon::Clock,
        C::Kick | C::RemoveFromGroup => Icon::UserX,
        C::Ban => Icon::Gavel,
        C::TransferOwnership | C::TransferGroupOwnership => Icon::Crown,
        C::LocalMute | C::SelfMute | C::ServerMute => Icon::MicOff,
        C::StreamMute => Icon::VolumeOff,
        C::SoundboardMute => Icon::Soundboard,
        C::DisableVideo => Icon::VideoOff,
        C::SelfDeafen | C::ServerDeafen => Icon::HeadphoneOff,
        C::MoveTo => Icon::Forward,
        C::Disconnect => Icon::PhoneOff,
        C::CreateChannel => Icon::CirclePlus,
        C::CreateCategory => Icon::FolderPlus,
        C::DuplicateChannel => Icon::CopyPlus,
        C::DeleteChannel => Icon::Trash,
        C::JoinThread | C::CloseThread | C::ReopenThread => Icon::Thread,
        C::EditThread | C::EditThreadTags => Icon::Pencil,
        C::ExpandThread => Icon::Maximize,
        C::SearchThread => Icon::Search,
        C::ThreadPins => Icon::Pin,
    }
}

/// What a menu row says for a choice.
pub fn label(choice: MenuChoice) -> &'static str {
    match choice {
        MenuChoice::MarkRead => tr("Mark As Read"),
        MenuChoice::JoinVoice => tr("Join Voice"),
        MenuChoice::OpenChat => tr("Open Chat"),
        MenuChoice::Profile => tr("Profile"),
        MenuChoice::Message => tr("Message"),
        MenuChoice::AddFriend => tr("Add Friend"),
        MenuChoice::AcceptFriend => tr("Accept Friend Request"),
        MenuChoice::CancelFriendRequest => tr("Cancel Friend Request"),
        MenuChoice::Pin => tr("Pin"),
        MenuChoice::Unpin => tr("Unpin"),
        MenuChoice::Call => tr("Start a Call"),
        MenuChoice::AddNote => tr("Add Note"),
        MenuChoice::AddNickname => tr("Add Friend Nickname"),
        MenuChoice::EditNickname => tr("Change Friend Nickname"),
        MenuChoice::AddLocalNickname => tr("Add nickname"),
        MenuChoice::EditLocalNickname => tr("Change local nickname"),
        MenuChoice::CloseDm => tr("Close DM"),
        MenuChoice::LeaveGroup => tr("Leave Group"),
        MenuChoice::EditGroup => tr("Edit Group"),
        MenuChoice::InviteToServer => tr("Invite to Server"),
        MenuChoice::Apps => tr("Apps"),
        MenuChoice::Unfriend => tr("Remove Friend"),
        MenuChoice::Ignore => tr("Ignore"),
        MenuChoice::Unignore => tr("Unignore"),
        MenuChoice::Block => tr("Block"),
        MenuChoice::Unblock => tr("Unblock"),
        MenuChoice::Mute => tr("Mute"),
        MenuChoice::Unmute => tr("Unmute"),
        MenuChoice::CopyLink => tr("Copy Link"),
        MenuChoice::CopyId => tr("Copy ID"),
        MenuChoice::Mention => tr("Mention"),
        MenuChoice::ServerNickname => tr("Change Nickname"),
        MenuChoice::Roles => tr("Roles"),
        MenuChoice::RemoveTimeout => tr("Remove Timeout"),
        MenuChoice::Timeout => tr("Timeout"),
        MenuChoice::Kick => tr("Kick"),
        MenuChoice::Ban => tr("Ban"),
        MenuChoice::TransferOwnership => tr("Transfer Ownership"),
        MenuChoice::RemoveFromGroup => tr("Remove From Group"),
        MenuChoice::TransferGroupOwnership => tr("Make Group Owner"),
        MenuChoice::LocalMute | MenuChoice::SelfMute => tr("Mute"),
        MenuChoice::StreamMute => tr("Mute Stream"),
        MenuChoice::SoundboardMute => tr("Mute Soundboard"),
        MenuChoice::DisableVideo => tr("Disable Video"),
        MenuChoice::SelfDeafen => tr("Deafen"),
        MenuChoice::MoveTo => tr("Move to"),
        MenuChoice::ServerMute => tr("Server Mute"),
        MenuChoice::ServerDeafen => tr("Server Deafen"),
        MenuChoice::Disconnect => tr("Disconnect"),
        MenuChoice::ChannelMute => tr("Mute"),
        MenuChoice::ChannelNotifications => tr("Notification Settings"),
        MenuChoice::MuteServer => tr("Mute Server"),
        MenuChoice::UnmuteServer => tr("Unmute Server"),
        MenuChoice::ServerNotifications | MenuChoice::FolderNotifications => {
            tr("Notification Settings")
        }
        MenuChoice::ServerPrivacy => tr("Privacy Settings"),
        MenuChoice::MuteFolder => tr("Mute Folder"),
        MenuChoice::UnmuteFolder => tr("Unmute Folder"),
        MenuChoice::FolderSettings => tr("Folder Settings"),
        MenuChoice::ShowAllChannels => tr("Show All Channels"),
        MenuChoice::HideMuted => tr("Hide Muted Channels"),
        MenuChoice::Invite => tr("Invite to Channel"),
        MenuChoice::AddFavorite => tr("Add to Favorites"),
        MenuChoice::RemoveFavorite => tr("Remove from Favorites"),
        MenuChoice::PinChannel => tr("Pin Channel to Top"),
        MenuChoice::UnpinChannel => tr("Unpin Channel"),
        MenuChoice::AddToChannelList => tr("Add to Channel List"),
        MenuChoice::RemoveFromChannelList => tr("Remove from Channel List"),
        MenuChoice::UnfollowCategory => tr("Unfollow Channel Category"),
        MenuChoice::CreateChannel => tr("Create Text Channel"),
        MenuChoice::CreateCategory => tr("Create Category"),
        MenuChoice::EditChannel => tr("Edit Channel"),
        MenuChoice::DuplicateChannel => tr("Duplicate Channel"),
        MenuChoice::DeleteChannel => tr("Delete Channel"),
        MenuChoice::LeaveServer => tr("Leave Server"),
        MenuChoice::JoinThread => tr("Join Thread"),
        MenuChoice::LeaveThread => tr("Leave Thread"),
        MenuChoice::EditThread => tr("Edit Thread"),
        MenuChoice::EditThreadTags => tr("Edit Tags"),
        MenuChoice::CloseThread => tr("Close Thread"),
        MenuChoice::ReopenThread => tr("Reopen Thread"),
        MenuChoice::ExpandThread => tr("Open in Full View"),
        MenuChoice::SearchThread => tr("Search"),
        MenuChoice::ThreadPins => tr("Pins"),
        MenuChoice::EditServerProfile => tr("Edit Per-server Profile"),
        MenuChoice::ServerSettings => tr("Server Settings"),
        MenuChoice::ServerBoost => tr("Server Boost"),
    }
}
