//! What the built-in plugins do in the window: stepping through messages to
//! reply to, picture searches, the narrator, and marking everything read.

use iced::{
    Task,
    keyboard::{Modifiers, key::Named},
};
use yapfast_core::{
    application::{Action, Compose},
    chat::ChatMessage,
    i18n::{self, tr},
    sounds::Sound,
};

use crate::{
    app::{App, Message},
    extras,
    menus::{MenuAct, MenuRow},
    pictures::Icon,
};

/// Ctrl with Up or Down chooses the message replied to, one before or after
/// the one now, and with Shift the one edited; past the newest, neither.
pub fn quick_reply(
    app: &mut App,
    named: Option<Named>,
    modifiers: Modifiers,
) -> Option<Task<Message>> {
    let up = match named? {
        Named::ArrowUp => true,
        Named::ArrowDown => false,
        _ => return None,
    };
    let edits = if modifiers == Modifiers::CTRL {
        false
    } else if modifiers == Modifiers::CTRL | Modifiers::SHIFT {
        true
    } else {
        return None;
    };
    if !app.layout.extras.on(extras::QUICK_REPLY)
        || !crate::composer::composer_look(app.ctx()).enabled
    {
        return None;
    }
    let now = if edits {
        app.composer.editing.clone()
    } else {
        app.client
            .state()
            .compose()
            .map(|Compose::Reply { item, .. }| item.clone())
    };
    let fits = |message: &ChatMessage| {
        !message.deleted && if edits { message.can_edit } else { message.can_reply }
    };
    let messages = &app.timeline.messages;
    let at = now.and_then(|item| messages.iter().position(|message| message.item == item));
    let next = if up {
        messages[..at.unwrap_or(messages.len())]
            .iter()
            .rposition(|message| fits(message))
    } else {
        at.and_then(|at| {
            messages[at + 1..]
                .iter()
                .position(|message| fits(message))
                .map(|after| at + 1 + after)
        })
    };
    let item = next.map(|index| messages[index].item.clone());
    Some(match item {
        Some(item) if edits => crate::edit::begin_edit(app, item),
        Some(item) => {
            app.client.dispatch(Action::Reply(item));
            app.sync()
        }
        None if up || at.is_none() => Task::none(),
        None => {
            app.client.dispatch(if edits {
                Action::CancelEdit
            } else {
                Action::CancelCompose
            });
            Task::batch([app.sync(), crate::composer::refocus(app)])
        }
    })
}

/// `text` as a web address's part.
fn quoted(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Where a message's Translate row leads: Google Translate with its text,
/// as much of it as an address holds.
pub fn translation(text: &str) -> String {
    let text: String = text.chars().take(1_500).collect();
    format!(
        "https://translate.google.com/?sl=auto&tl=en&op=translate&text={}",
        quoted(&text)
    )
}

/// A picture's Search Image row: the sites that look for one by its address.
pub fn search_row(address: &str) -> MenuRow {
    const SITES: [(&str, &str); 5] = [
        ("Google Lens", "https://lens.google.com/uploadbyurl?url="),
        ("Yandex", "https://yandex.com/images/search?rpt=imageview&url="),
        (
            "Bing",
            "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:",
        ),
        ("TinEye", "https://www.tineye.com/search?url="),
        ("SauceNAO", "https://saucenao.com/search.php?url="),
    ];
    let address = quoted(address);
    MenuRow {
        submenu: SITES
            .iter()
            .map(|(name, site)| {
                MenuRow::plain(MenuAct::OpenTextLink, *name).key(format!("{site}{address}"))
            })
            .collect(),
        ..MenuRow::new(MenuAct::OpenTextLink, tr("Search Image"), Icon::Search)
    }
}

/// Everyone else in the call, by id and name, whose coming and going the
/// narrator tells.
pub fn in_call(app: &App) -> Vec<(String, String)> {
    let voice = &app.client.state().voice;
    if !voice.active() {
        return Vec::new();
    }
    voice
        .participants
        .iter()
        .filter(|person| !person.local && person.connected)
        .map(|person| (person.person.clone(), person.user.clone()))
        .collect()
}

/// Says who came or went when `sound` tells of one.
pub fn narrate(app: &App, sound: Sound, before: &[(String, String)], after: &[(String, String)]) {
    if !app.layout.extras.on(extras::NARRATOR) || app.client.state().voice.deafened {
        return;
    }
    let missing = |from: &[(String, String)], to: &[(String, String)]| {
        to.iter()
            .find(|(id, _)| !from.iter().any(|(known, _)| known == id))
            .map(|(_, name)| name.clone())
    };
    let words = match sound {
        Sound::Join => {
            missing(before, after).map(|name| i18n::fill(tr("{} joined"), &[&name]))
        }
        Sound::Leave => {
            missing(after, before).map(|name| i18n::fill(tr("{} left"), &[&name]))
        }
        _ => None,
    };
    if let Some(words) = words {
        crate::speech::say("narrator", &words);
    }
}

/// Marks every server with something unread read.
pub fn read_all(app: &mut App) {
    let state = app.client.state();
    let servers: Vec<String> = state
        .servers
        .iter()
        .filter(|server| state.unread_channels(&server.id).next().is_some())
        .map(|server| server.id.clone())
        .collect();
    for server in servers {
        app.client.dispatch(Action::MarkRead(server));
    }
}

/// Hides a server from the list, or shows it there again.
pub fn hide_server(app: &mut App, server: String, hides: bool) {
    let hidden = &mut app.layout.extras.hidden_servers;
    if hides {
        hidden.insert(server);
    } else {
        hidden.remove(&server);
    }
    keep(app);
}

/// Keeps the plugins' choices in `layout.json`.
fn keep(app: &App) {
    crate::layout::store(app.client.root(), "extras", &app.layout.extras);
}

/// The places of a message's own files among its attachments.
pub fn files(message: &ChatMessage) -> impl Iterator<Item = usize> {
    message
        .attachments
        .iter()
        .enumerate()
        .filter(|(_, file)| {
            !file.from_embed
                && file.placement == yapfast_core::chat::Placement::Message
                && file.url.is_some()
        })
        .map(|(at, _)| at)
}

/// Asks for a folder and saves every file of `item` in it.
pub fn save_all(app: &App, item: String) -> Task<Message> {
    if app.client.state().message(&item).is_none() {
        return Task::none();
    }
    Task::perform(
        async move {
            rfd::AsyncFileDialog::new()
                .set_title(tr("Save All Files"))
                .pick_folder()
                .await
                .map(|folder| folder.path().to_owned())
        },
        move |folder| Message::Image(crate::image_viewer::Event::SavedAll(item.clone(), folder)),
    )
}

/// A name for each of `names` that no file in `folder` has, nor another of
/// them.
pub fn free_names(folder: &std::path::Path, names: &[String]) -> Vec<std::path::PathBuf> {
    let mut taken = std::collections::HashSet::new();
    names
        .iter()
        .map(|name| {
            let path = std::path::Path::new(name);
            let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("file");
            let kind = path
                .extension()
                .and_then(|kind| kind.to_str())
                .map(|kind| format!(".{kind}"))
                .unwrap_or_default();
            (0..)
                .map(|again| match again {
                    0 => folder.join(format!("{stem}{kind}")),
                    again => folder.join(format!("{stem}_{again}{kind}")),
                })
                .find(|path| {
                    !path.exists() && taken.insert(path.to_string_lossy().to_lowercase())
                })
                .expect("one of endless names")
        })
        .collect()
}

/// The limit of a voice channel that's full for this account, which someone
/// who may move members isn't kept out by.
fn full(app: &App, id: &str) -> bool {
    let state = app.client.state();
    let Some(room) = state.rooms.iter().find(|room| room.id == id && room.voice) else {
        return false;
    };
    let me = state.discord_user.as_deref();
    room.voice_limit
        .is_some_and(|limit| room.people.len() >= usize::from(limit.get()))
        && !room.people.iter().any(|person| Some(person.id.as_str()) == me)
        && !app
            .client
            .app
            .may(id, yapfast_core::chat::Permission::MoveMembers)
}

/// WaitForSlot: a click on a full voice channel waits for someone to leave,
/// and another click stops waiting. Whether it was one.
pub fn wait_for_slot(app: &mut App, id: &str) -> bool {
    if !app.layout.extras.on(extras::WAIT_FOR_SLOT) || !full(app, id) {
        return false;
    }
    if app.call.waiting.as_deref() == Some(id) {
        app.call.waiting = None;
    } else {
        app.call.waiting = Some(id.to_owned());
    }
    true
}

/// How long after the app closed VoiceRejoin still goes back, in seconds,
/// and how often a call's time is kept.
const REJOINS_WITHIN: u64 = 300;
const KEPT_EVERY: u64 = 60;

/// After the core's state changed: joins the channel waited for once there's
/// room, keeps which call this account is in, and goes back into the one the
/// app closed in.
pub fn follow_call(app: &mut App) {
    if let Some(room) = app.call.waiting.clone()
        && !full(app, &room)
    {
        app.call.waiting = None;
        app.client.dispatch(Action::SelectRoom(room));
    }
    let now = yapfast_core::clock::now_ms() / 1000;
    let state = app.client.state();
    let here = state
        .voice
        .active()
        .then(|| state.voice.room.clone())
        .flatten();
    if !app.layout.extras.on(extras::VOICE_REJOIN) {
        app.call.rejoins = false;
        return;
    }
    match here {
        Some(room) => {
            app.call.rejoins = false;
            app.call.was_in = true;
            let kept = &mut app.layout.extras.last_call;
            let due = !kept
                .as_ref()
                .is_some_and(|(known, at)| *known == room && now < at + KEPT_EVERY);
            if due {
                *kept = Some((room, now));
                keep(app);
            }
        }
        // Left by the person, so there's nothing to go back into.
        None if std::mem::take(&mut app.call.was_in) => {
            app.layout.extras.last_call = None;
            keep(app);
        }
        None if app.call.rejoins => {
            let Some((room, at)) = app.layout.extras.last_call.clone() else {
                app.call.rejoins = false;
                return;
            };
            if now > at + REJOINS_WITHIN {
                app.call.rejoins = false;
                return;
            }
            // Once it's listed, with someone in it.
            let goes_on = state.discord_online
                && state
                    .rooms
                    .iter()
                    .any(|known| known.id == room && !known.people.is_empty());
            if goes_on {
                app.call.rejoins = false;
                app.client.dispatch(Action::RequestJoinVoice(room));
            }
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_saved_together_never_write_over_one_another() {
        let folder = tempfile::tempdir().expect("a folder");
        std::fs::write(folder.path().join("cat.png"), b"here already").expect("a file");
        let names = ["cat.png", "Cat.PNG", "notes"].map(str::to_owned);
        let free: Vec<String> = free_names(folder.path(), &names)
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(free[0], "cat_1.png");
        assert_ne!(free[0].to_lowercase(), free[1].to_lowercase());
        assert_eq!(free[2], "notes");
    }

    #[test]
    fn an_address_is_kept_whole_in_a_search() {
        let row = search_row("https://cdn.example.com/a b.png?ex=1&is=2");
        assert_eq!(row.submenu.len(), 5);
        assert!(
            row.submenu[0]
                .key
                .ends_with("https%3A%2F%2Fcdn.example.com%2Fa%20b.png%3Fex%3D1%26is%3D2")
        );
        assert!(translation("héllo & co").ends_with("text=h%C3%A9llo%20%26%20co"));
    }
}
