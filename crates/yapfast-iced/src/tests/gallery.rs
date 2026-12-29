//! Every screen drawn once into `YAPFAST_GALLERY`, to look them over after a
//! change of icons, colours or spacing. Not run with the rest.

use std::path::{Path, PathBuf};

use iced::{Point, Settings, Size};
use iced_test::Simulator;

use super::{calls, preview, redraw};
use crate::{
    app::{App, Message},
    call::{Event, Popup},
    picker::{Tab, Target},
    settings::Section,
};

const SIZE: Size = Size::new(1280.0, 760.0);

fn shot(app: &App, folder: &Path, name: &str) {
    // A popup starts to open as it's first drawn.
    redraw(app);
    std::thread::sleep(std::time::Duration::from_millis(220));
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    ui.snapshot(&iced::Theme::Dark)
        .expect("drawn")
        .matches_image(folder.join(name))
        .expect("written");
}

#[test]
#[ignore = "draws pictures to look at"]
fn every_screen() {
    let folder = PathBuf::from(std::env::var_os("YAPFAST_GALLERY").expect("YAPFAST_GALLERY"));
    std::fs::create_dir_all(&folder).expect("the folder");
    let (mut app, _kept) = preview();
    app.shell.frame = SIZE;
    let _ = app.sync();
    shot(&app, &folder, "00-home");
    for (at, section) in [
        Section::Account,
        Section::Profiles,
        Section::Voice,
        Section::Messages,
        Section::LanguageTime,
        Section::Accessibility,
        Section::Notifications,
        Section::Discord,
        Section::Sounds,
        Section::Advanced,
        Section::Appearance,
        Section::Themes,
        Section::Window,
        Section::Games,
        Section::ConnectedApps,
        Section::Keybinds,
        Section::Plugins,
        Section::StreamerMode,
        Section::About,
    ]
    .into_iter()
    .enumerate()
    {
        let (mut app, _kept) = preview();
        app.shell.frame = SIZE;
        super::settings::open(&mut app, section);
        app.shell.frame = SIZE;
        crate::window_bar::fit_window(&mut app);
        shot(&app, &folder, &format!("{:02}-settings-{section:?}", at + 1));
    }
    for (name, tab) in [
        ("30-emoji", Tab::Emoji),
        ("31-gifs", Tab::Gifs),
        ("32-stickers", Tab::Stickers),
    ] {
        let (mut app, _kept) = preview();
        app.shell.frame = SIZE;
        let _ = app.sync();
        let _ = app.update(Message::OpenPicker(Target::Composer, tab));
        shot(&app, &folder, name);
    }
    let (mut app, _kept, _) = calls::in_call();
    app.shell.frame = SIZE;
    let _ = app.sync();
    shot(&app, &folder, "40-call");
    for (name, popup) in [
        ("41-call-input", Popup::Input),
        ("42-call-output", Popup::Output),
        ("43-call-more", Popup::MoreOptions),
        ("44-call-soundboard", Popup::Soundboard),
        ("45-call-camera", Popup::Camera),
    ] {
        let (mut app, _kept, _) = calls::in_call();
        app.shell.frame = SIZE;
        app.call.spot.set(iced::Rectangle::new(
            Point::new(560.0, 600.0),
            Size::new(40.0, 40.0),
        ));
        let _ = crate::call::update(&mut app, Event::Open(popup));
        shot(&app, &folder, name);
    }
    let (mut app, _kept) = calls::share_popup(SIZE, calls::sources(3));
    shot(&app, &folder, "46-share");
    app.call.spot.set(iced::Rectangle::new(
        Point::new(1000.0, 700.0),
        Size::new(40.0, 40.0),
    ));
    let _ = crate::call::update(&mut app, Event::Share(crate::call::ShareEvent::Settings));
    shot(&app, &folder, "47-share-gear");
}

/// The share popup over a window as large as a screen, with what the folder
/// `YAPFAST_SHARE` holds in its tiles: `names.txt`, a line for each of kind
/// (`screen` or `window`) and title, and beside it `picture-N.png` and
/// `icon-N.png`, as cut from a picture of Discord's own popup to compare.
#[test]
#[ignore = "draws pictures to look at"]
fn the_share_popup_beside_discords() {
    use crate::call::{
        ShareEvent,
        popups::share::{Choice, Seen, SourcePreview, Tab, choose},
    };
    use iced::advanced::image::Handle;
    use yapfast_core::{
        stream_worker::{Shareable, Source},
        voice::Resolution,
    };
    let folder = PathBuf::from(std::env::var_os("YAPFAST_GALLERY").expect("YAPFAST_GALLERY"));
    let from = PathBuf::from(std::env::var_os("YAPFAST_SHARE").expect("YAPFAST_SHARE"));
    let picture = |name: String| {
        let picture = image::open(from.join(name)).ok()?.into_rgba8();
        let size = picture.dimensions();
        let mut pixels = picture.into_raw();
        crate::canvas::to_native(&mut pixels);
        Some((Handle::from_rgba(size.0, size.1, pixels), size))
    };
    let (mut listed, mut seen) = (vec![], vec![]);
    let names = std::fs::read_to_string(from.join("names.txt")).expect("names.txt");
    for (at, line) in names.lines().enumerate() {
        let (kind, title) = line.split_once(' ').expect("a kind and a title");
        let id = at as u64;
        let source = match kind {
            "screen" => Source::Display(id),
            _ => Source::Window(id),
        };
        if let Some((handle, shown)) = picture(format!("picture-{at}.png")) {
            let source_size = (1920, 1080);
            seen.push(Seen::Picture(
                source.clone(),
                SourcePreview {
                    handle,
                    shown,
                    source: source_size,
                },
            ));
        }
        if let Some((icon, _)) = picture(format!("icon-{at}.png")) {
            seen.push(Seen::Icon(id, icon));
        }
        listed.push(Shareable {
            source,
            title: title.into(),
            program: None,
            process: None,
        });
    }
    let (mut app, _kept) = calls::share_popup(Size::new(1920.0, 1080.0), listed);
    let count = app.call.listings;
    let _ = crate::call::update(
        &mut app,
        Event::Share(ShareEvent::Seen(count, std::sync::Arc::new(seen))),
    );
    let _ = choose(&mut app, Choice::Resolution(Resolution::P720));
    let _ = choose(&mut app, Choice::Fps(60));
    app.win.menu = None;
    shot(&app, &folder, "share-applications");
    let tab = |app: &mut App, tab| {
        let _ = crate::call::update(app, Event::Share(ShareEvent::Tab(tab)));
    };
    tab(&mut app, Tab::Screens);
    shot(&app, &folder, "share-screens");
    tab(&mut app, Tab::Devices);
    shot(&app, &folder, "share-devices");
    tab(&mut app, Tab::Applications);
    // Where the gear is, as a press on it says.
    app.call.spot.set(iced::Rectangle::new(
        Point::new(481.0 + 894.0, 168.0 + 688.0 - 32.0),
        Size::new(40.0, 40.0),
    ));
    let _ = crate::call::update(&mut app, Event::Share(ShareEvent::Settings));
    shot(&app, &folder, "share-gear");
    if let Some(menu) = &mut app.win.menu {
        menu.sub = Some(5);
        menu.lit = Some(5);
    }
    shot(&app, &folder, "share-gear-rates");
    app.win.menu = None;
    // The pointer on a tile.
    redraw(&app);
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let at = Point::new(720.0, 380.0);
    ui.point_at(at);
    ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at })]);
    ui.snapshot(&iced::Theme::Dark)
        .expect("drawn")
        .matches_image(folder.join("share-pointed"))
        .expect("written");
}

/// A flat picture, one colour all over.
fn flat(rgb: u32) -> std::sync::Arc<yapfast_core::chat::Picture> {
    use yapfast_core::chat::{Picture, Pixels};
    // Kept as the renderer takes them, blue first.
    let pixel = [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8, 255];
    std::sync::Arc::new(Picture {
        width: 8,
        height: 8,
        rgba: Pixels::new(8, 8, (0..64).flat_map(|_| pixel).collect()),
        animation: None,
    })
}

/// The person the reference pages under `discord-electron/reference` show.
fn reference_person(profile: &mut yapfast_core::chat::Profile, own: bool) {
    use yapfast_core::chat::{ProfileBadge, ProfileFriend, ProfileRole, ProfileServer};
    let count = if own { 9 } else { 2 };
    profile.name = if own { "Alice" } else { "Riley" }.into();
    profile.handle = if own { "alice.example" } else { "riley.example" }.into();
    profile.pronouns = if own { "" } else { "they/them" }.into();
    profile.avatar = Some("flat:c06070".into());
    profile.banner = None;
    profile.accent = Some(0xc0_60_70);
    profile.theme = None;
    profile.style = None;
    profile.decoration = None;
    profile.effect = None;
    profile.frame = [].into();
    profile.connections.clear();
    profile.note.clear();
    profile.bio = "Making small games in my spare time.\nI like trains, tea and long walks.\nAsk me about pixel art!\nFourth line of my bio.\nFifth line.".into();
    profile.tag = own.then(|| yapfast_core::chat::ServerTag {
        text: "BOB".into(),
        badge: Some("flat:a3643f".into()),
        guild: None,
    });
    profile.badges = ["5865f2", "ff73fa", "3ba55c", "faa61a", "ed4245", "57f287"]
        .iter()
        .cycle()
        .take(count)
        .map(|colour| ProfileBadge {
            description: "A badge".into(),
            icon: format!("flat:{colour}"),
            link: None,
            level: None,
        })
        .collect();
    profile.roles = [
        ("Moderator", 0x34_98_db),
        ("Artist", 0xe6_7e_22),
        ("Night Owl", 0x9b_59_b6),
        ("Early", 0x2e_cc_71),
    ]
    .map(|(name, color)| ProfileRole {
        id: name.into(),
        name: name.into(),
        color: Some(color),
    })
    .into();
    profile.friends = ["c06070", "77aabb", "6666cc"]
        .map(|colour| ProfileFriend {
            id: format!("14{colour}"),
            name: colour.into(),
            avatar: Some(format!("flat:{colour}")),
        })
        .into();
    profile.servers = ["One", "Two", "Three", "Four"]
        .map(|name| ProfileServer {
            id: name.into(),
            name: name.into(),
            icon: None,
            banner: None,
            members: None,
            channels: 1,
            nick: None,
        })
        .into();
    profile.created = Some("Mar 14, 2019".into());
}

const FLATS: [u32; 11] = [
    0xc06070, 0x77aabb, 0x6666cc, 0xa3643f, 0x5865f2, 0xff73fa, 0x3ba55c, 0xfaa61a, 0xed4245,
    0x57f287, 0x7ee35c,
];

/// Someone's card, panel and full profile, beside Discord's own from its
/// styles: `YAPFAST_GALLERY` gets a picture of each.
#[test]
#[ignore = "draws pictures to look at"]
fn profiles() {
    use yapfast_core::chat::{Activity, ActivityKind};
    let folder = PathBuf::from(std::env::var_os("YAPFAST_GALLERY").expect("YAPFAST_GALLERY"));
    std::fs::create_dir_all(&folder).expect("the folder");
    let person = |app: &App, name: &str| {
        app.client
            .state()
            .members
            .iter()
            .flatten()
            .flat_map(|members| members.iter())
            .find(|member| member.name == name)
            .map(|member| member.id.clone())
            .expect("in the preview")
    };
    let game = Activity {
        details: Some("Building a rail network".into()),
        state: Some("In a group".into()),
        application_id: Some("1".into()),
        large_image: Some("flat:7ee35c".into()),
        start: Some(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a clock")
                .as_millis() as u64
                - 2_527_000,
        ),
        ..Activity::new(ActivityKind::Playing, "Factorio")
    };
    for (name, own, theme) in [
        ("64-full-plain", false, None),
        ("65-full-dark", false, Some([0x5a_2a_7a, 0x1d_3b_6b])),
        ("66-full-light", false, Some([0xf0_c8_d8, 0xa8_d8_f0])),
        ("67-full-own", true, None),
        ("60-card-plain", false, None),
        ("61-card-dark", false, Some([0x5a_2a_7a, 0x1d_3b_6b])),
        ("62-card-light", false, Some([0xf0_c8_d8, 0xa8_d8_f0])),
        ("63-card-own", true, None),
    ] {
        let (mut app, _kept) = preview();
        app.shell.frame = SIZE;
        let _ = app.sync();
        let user = person(&app, "Riley");
        super::change(&mut app, |state| {
            if own {
                state.discord_user = Some(user.clone());
            }
            for colour in FLATS {
                state
                    .pictures
                    .insert(format!("flat:{colour:06x}"), flat(colour));
            }
            let members = state
                .members
                .as_mut()
                .and_then(|members| members.as_mut().ok());
            for member in std::sync::Arc::make_mut(members.expect("members")) {
                if member.id == user {
                    member.activities = if own {
                        std::sync::Arc::from([])
                    } else {
                        std::sync::Arc::from([
                            game.clone(),
                            Activity::new(ActivityKind::Playing, "Hades"),
                        ])
                    };
                    member.presence = Some(yapfast_core::chat::Presence::Online);
                    member.activity =
                        (!own).then(|| "Back later, gone for a walk".to_owned());
                }
            }
        });
        if name.contains("full") {
            app.shell.frame = Size::new(1280.0, 860.0);
            app.client
                .dispatch(yapfast_core::application::Action::ShowProfile { user, large: true });
            let _ = app.sync();
        } else {
            let _ = app.open_card(user, Point::new(500.0, 20.0));
        }
        let view = app
            .client
            .app
            .state
            .profile
            .as_mut()
            .map(std::sync::Arc::make_mut)
            .expect("open");
        reference_person(&mut view.profile, own);
        view.profile.theme = theme;
        if let Some([first, _]) = theme {
            view.profile.accent = Some(first);
        }
        let _ = app.sync();
        shot(&app, &folder, name);
    }
}

/// The account's popover, opened by a click on its picture in the whole
/// window, with its menus' choices beside it.
#[test]
#[ignore = "draws pictures to look at"]
fn account() {
    use yapfast_core::chat::{DiscordAccount, Profile};
    let folder = PathBuf::from(std::env::var_os("YAPFAST_GALLERY").expect("YAPFAST_GALLERY"));
    std::fs::create_dir_all(&folder).expect("the folder");
    for (name, signed_in, theme) in [
        ("70-account-preview", false, None),
        ("71-account-plain", true, None),
        ("72-account-dark", true, Some([0x5a_2a_7a, 0x1d_3b_6b])),
        ("73-account-light", true, Some([0xf0_c8_d8, 0xa8_d8_f0])),
    ] {
        let (mut app, _kept) = preview();
        app.shell.frame = SIZE;
        super::change(&mut app, |state| {
            for colour in FLATS {
                let picture = flat(colour);
                let url = format!("flat:{colour:06x}");
                state.pictures.insert(url, picture);
            }
            if signed_in {
                state.discord_user = Some("42".into());
                state.discord_linked = true;
                state.discord_presence = Some(yapfast_core::chat::AccountPresence::Idle);
                let account = |id: &str, name: &str| DiscordAccount {
                    needs_login: false,
                    id: id.into(),
                    username: name.into(),
                    name: name.into(),
                    avatar: None,
                };
                state.discord_accounts = vec![account("42", "alex"), account("43", "alex_alt")];
                state.discord_active = "42".into();
                let mut profile = Profile {
                    id: "42".into(),
                    ..Default::default()
                };
                reference_person(&mut profile, true);
                profile.theme = theme;
                state.account_profile = Some(std::sync::Arc::new(profile));
            }
        });
        let _ = app.sync();
        let row = crate::account::HEIGHT / 2.0 + crate::account::INSET;
        super::interact(&mut app, |ui| {
            ui.point_at(Point::new(36.0, SIZE.height - row));
            ui.simulate(iced_test::simulator::click());
        });
        assert!(app.status.popover.is_some(), "the click opens it");
        shot(&app, &folder, name);
        if name.contains("plain") {
            for (name, event) in [
                ("74-account-statuses", crate::status::Event::Expand),
                (
                    "76-account-times",
                    crate::status::Event::Times(Some(
                        yapfast_core::chat::AccountPresence::DoNotDisturb,
                    )),
                ),
                ("75-account-accounts", crate::status::Event::Accounts),
            ] {
                let _ = app.update(Message::Status(event));
                shot(&app, &folder, name);
            }
        }
    }
}

/// The call's bar, and the share kept in the window's corner once another
/// place is open, pointed at.
#[test]
#[ignore = "draws pictures to look at"]
fn sharing() {
    use yapfast_core::{application::Action, voice};
    let folder = PathBuf::from(std::env::var_os("YAPFAST_GALLERY").expect("YAPFAST_GALLERY"));
    std::fs::create_dir_all(&folder).expect("the folder");
    let (mut app, _kept, _) = calls::in_call();
    app.shell.frame = SIZE;
    let _ = app.sync();
    super::change(&mut app, |state| {
        state.voice.phase = voice::Phase::Connected;
        state.voice.can_film = true;
        state.voice.sharing = Some(voice::Sharing {
            phase: voice::SharePhase::Live,
            gpu_encoding_fallback: false,
            resolution: Default::default(),
            source_size: None,
            source_title: None,
            frames: std::sync::Arc::new(yapfast_core::frames::Frames::create(16, 16).unwrap()),
            viewers: vec![],
        });
    });
    shot(&app, &folder, "50-call-sharing");
    app.client.dispatch(Action::SelectRoom("general".into()));
    let _ = app.sync();
    let size = crate::call::corner::corner_size(&app);
    let grip = crate::call::corner::grip(&app);
    redraw(&app);
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let middle = Point::new(
        grip.x + size.width / 2.0,
        grip.y + grip.height - size.height / 2.0,
    );
    ui.point_at(middle);
    ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
        position: middle,
    })]);
    for _ in 0..3 {
        ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
            std::time::Instant::now(),
        ))]);
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    ui.snapshot(&iced::Theme::Dark)
        .expect("drawn")
        .matches_image(folder.join("51-corner"))
        .expect("written");
}
