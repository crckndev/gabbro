//! Go Live's popup, as Discord's: what there is to share on three tabs, each
//! screen and window with its picture, a new one as it changes, and one click
//! to share it; under them what the stream will be like, and a gear whose menu
//! changes that. And the live stream's own menus.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Point, Shadow, Size, Task, Vector,
    advanced::image::Handle,
    widget::{Space, button, column, container, opaque, operation, row, stack, text},
};
use yapfast_core::{
    application::Action,
    stream_worker::{self, Report, Shareable, Source, Worker},
    voice::{Command, Resolution, StreamAudio, StreamMode, StreamQuality},
};

use crate::call::{Event, Popup};
use crate::{
    app::{App, Message, NOBODY},
    controls::{self, Check},
    ctx::Ctx,
    fonts::{MEDIUM, SEMIBOLD},
    menus::{Menu, MenuAct, MenuRow},
    pictures::Icon,
    style::{fill, hex, round, rounded},
    widgets::{Anchor, Pic, scroll_view},
};
use yapfast_core::i18n::{self, tr};

/// The popup's size with the window's room for it, its edge not counted, and
/// how far it stays from the window's sides.
const WIDEST: f32 = 958.0;
const TALLEST: f32 = 720.0;
const ROOM: f32 = 24.0;
/// Over what's in it, and under it.
const OVER: f32 = 8.0;
const UNDER: f32 = 16.0;
/// At its sides, and at the right of the list its scroll bar's room too.
const SIDE: f32 = 24.0;
const GUTTER: f32 = 16.0;
/// Between two tiles side by side, and over one another.
const ACROSS: f32 = 16.0;
const DOWN: f32 = 24.0;
/// How far out of a tile's picture its ring is.
const RING: f32 = 4.0;
/// The widest a tile's picture gets.
const PICTURE: f32 = 447.0;
/// A tile's name, and a window's icon in it.
const NAME: f32 = 18.0;
const ICON: f32 = 16.0;

const RESOLUTIONS: [(Resolution, &str); 5] = [
    (Resolution::P480, "480p"),
    (Resolution::P720, "720p"),
    (Resolution::P1080, "1080p"),
    (Resolution::P1440, "1440p"),
    (Resolution::Source, i18n::later("Source")),
];

/// Used by the share control and the local stream tile.
pub(super) fn live_quality_rows(voice: &yapfast_core::voice::State) -> Vec<crate::menus::MenuRow> {
    use yapfast_core::voice::SharePhase;

    let Some(sharing) = voice
        .sharing
        .as_ref()
        .filter(|share| share.phase == SharePhase::Live)
    else {
        return Vec::new();
    };
    let heading = |label, separated| MenuRow {
        separated,
        ..heading(label)
    };
    let choice = |act, label: std::borrow::Cow<'static, str>, selected| MenuRow {
        check: Check::Radio(selected),
        ..MenuRow::plain(act, label)
    };
    let mut rows = vec![heading("Frame rate", false)];
    let current = voice.quality.streamed().1;
    rows.extend(StreamQuality::FRAME_RATES.map(|fps| {
        choice(
            MenuAct::StreamFps(fps),
            format!("{fps} FPS").into(),
            fps == current,
        )
    }));
    // A plugin can start a stream at a rate outside the menu's presets.
    if !StreamQuality::FRAME_RATES.contains(&current) {
        rows.push(MenuRow {
            disabled: true,
            ..choice(MenuAct::Event, format!("{current} FPS").into(), true)
        });
    }
    rows.push(heading("Resolution", true));
    for (resolution, label) in RESOLUTIONS {
        let supported = resolution == Resolution::Source
            || sharing
                .source_size
                .is_none_or(|(_, height)| resolution.bounds().1 <= height);
        let selected = resolution == sharing.resolution;
        // A window can shrink below the selected limit and grow back.
        if supported || selected {
            rows.push(MenuRow {
                disabled: !supported,
                ..choice(
                    MenuAct::StreamResolution(resolution),
                    label.into(),
                    selected,
                )
            });
        }
    }
    rows
}

pub(in crate::call) fn open_quality(app: &mut App) -> Task<Message> {
    if app.client.state().voice.sharing.is_none() {
        return super::open_popup(app, Popup::Share);
    }
    let rows = live_quality_rows(&app.client.state().voice);
    if rows.is_empty() {
        return Task::none();
    }
    let spot = app.call.spot.get();
    super::close_popup(app);
    app.win.menu = Some(
        Menu::new(spot.position(), rows)
            .width(crate::menus::MENU_NARROWEST)
            .anchor(Anchor::Bottom),
    );
    operation::focus(NOBODY)
}

pub(in crate::call) fn open_stream_settings(app: &mut App) -> Task<Message> {
    let voice = &app.client.state().voice;
    if voice.sharing.is_none() {
        return super::open_popup(app, Popup::Share);
    }
    let quality = live_quality_rows(voice);
    let mut stop = MenuRow::new(MenuAct::StopSharing, "Stop Streaming", Icon::ScreenShareOff);
    stop.danger = true;
    let rows = vec![
        stop,
        MenuRow {
            disabled: quality.is_empty(),
            ..MenuRow::new(MenuAct::ChangeStream, "Change Stream", Icon::ScreenShare)
        },
        MenuRow {
            disabled: quality.is_empty(),
            submenu: quality,
            ..MenuRow::plain(MenuAct::Event, "Stream Quality")
        },
        MenuRow {
            check: Check::Box(voice.stream_audio != StreamAudio::Off),
            ..MenuRow::plain(MenuAct::StreamAudio, "Share Stream Audio")
        },
    ];
    let spot = app.call.spot.get();
    super::close_popup(app);
    app.win.menu =
        Some(Menu::new(spot.position(), rows).anchor(Anchor::Bottom));
    operation::focus(NOBODY)
}

pub(crate) fn toggle_audio(app: &mut App, enabled: bool) -> Task<Message> {
    let voice = &app.client.state().voice;
    if voice.sharing.is_none() {
        return Task::none();
    }
    let audio = if enabled {
        app.call
            .last_stream_audio
            .clone()
            .unwrap_or(StreamAudio::All)
    } else {
        StreamAudio::Off
    };
    app.client
        .dispatch(Action::Voice(Command::StreamAudio(audio)));
    app.sync()
}

pub(crate) fn change_quality(app: &mut App, command: Command) -> Task<Message> {
    app.client.dispatch(Action::Voice(command));
    app.sync()
}

/// What the rows under it in a menu are.
fn heading(label: impl Into<std::borrow::Cow<'static, str>>) -> MenuRow {
    MenuRow {
        disabled: true,
        check: Check::Heading,
        ..MenuRow::plain(MenuAct::Event, label)
    }
}

/// One of the popup's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Applications,
    Screens,
    /// Cameras, and what passes for one, such as a capture card.
    Devices,
}

impl Tab {
    const ALL: [(Self, &str, Icon); 3] = [
        (Self::Applications, i18n::later("Applications"), Icon::Browser),
        (Self::Screens, i18n::later("Entire Screen"), Icon::Screen),
        (Self::Devices, i18n::later("Devices"), Icon::Video),
    ];

    /// The one that shows `source`.
    fn of(source: &Source) -> Self {
        match source {
            Source::Camera(_) => Self::Devices,
            Source::Display(_) => Self::Screens,
            _ => Self::Applications,
        }
    }
}

/// A screen's or window's picture, as large as it shows, and the size of what
/// it's of.
#[derive(Clone, Debug)]
pub struct SourcePreview {
    pub handle: Handle,
    pub shown: (u32, u32),
    pub source: (u32, u32),
}

/// What the thread listing what there is to share saw.
#[derive(Clone, Debug)]
pub enum Seen {
    /// All there is now, in the system's order.
    Listed(Vec<Shareable>),
    /// The icon of the window with this id.
    Icon(u64, Handle),
    Picture(Source, SourcePreview),
}

/// What's done in the popup.
#[derive(Clone, Debug)]
pub enum ShareEvent {
    /// Seen for the popup opened as this one.
    Seen(u64, Arc<Vec<Seen>>),
    Tab(Tab),
    /// A click on a tile: it's shared, or, a camera, chosen.
    Pick(Source),
    /// The gear's menu opens.
    Settings,
    /// The Stream button shares the camera chosen.
    Go,
}

/// A choice in the gear's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Mode(StreamMode),
    Resolution(Resolution),
    Fps(u32),
    Muted,
    HidePreview,
}

/// The worker that lists what there is to share, for as long as the popup is
/// open.
#[derive(Default)]
struct Lists {
    closed: bool,
    worker: Option<Worker>,
}

fn lists(held: &Mutex<Lists>) -> MutexGuard<'_, Lists> {
    held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The popup while it's open.
pub struct Share {
    pub tab: Tab,
    /// What there is to share, in the order it shows; none until it's known.
    pub listed: Option<Vec<Shareable>>,
    icons: HashMap<u64, Handle>,
    pictures: HashMap<Source, SourcePreview>,
    /// The camera chosen, which the Stream button shares.
    pub camera: Option<Source>,
    pub quality: StreamQuality,
    /// The stream's own sound stays out of it.
    pub muted: bool,
    /// It changes what's shared, and the stream goes on.
    pub switching: bool,
    opened: Instant,
    count: u64,
    lists: Arc<Mutex<Lists>>,
}

impl Drop for Share {
    fn drop(&mut self) {
        let worker = {
            let mut lists = lists(&self.lists);
            lists.closed = true;
            lists.worker.take()
        };
        // It's waited for while it stops.
        if let Some(worker) = worker {
            std::thread::spawn(move || drop(worker));
        }
    }
}

/// How early a window comes, the highest first, as Discord's popup has them:
/// games being played, browsers, everything else, and this app's own last.
fn rank(listed: &Shareable, games: &[u32]) -> u8 {
    const BROWSERS: [&str; 5] = [
        "chrome.exe",
        "opera.exe",
        "firefox.exe",
        "brave.exe",
        "msedge.exe",
    ];
    match listed.process {
        Some(process) if process == std::process::id() => 0,
        Some(process) if games.contains(&process) => 3,
        _ if listed
            .program
            .as_deref()
            .is_some_and(|program| BROWSERS.contains(&program)) =>
        {
            2
        }
        _ => 1,
    }
}

impl Share {
    fn take(&mut self, seen: &Seen, games: &[u32]) {
        match seen {
            Seen::Listed(listed) => {
                let mut listed = listed.clone();
                // Where the system's own dialog picks a screen or window,
                // the first tile asks it.
                if stream_worker::portal_picks() {
                    listed.insert(
                        0,
                        Shareable {
                            source: Source::Screen,
                            title: tr("Screen or window").into(),
                            program: None,
                            process: None,
                        },
                    );
                }
                listed.sort_by_key(|listed| std::cmp::Reverse(rank(listed, games)));
                let there = |source: &Source| listed.iter().any(|listed| listed.source == *source);
                self.pictures.retain(|source, _| there(source));
                self.icons.retain(|&id, _| there(&Source::Window(id)));
                self.camera.take_if(|camera| !there(camera));
                self.listed = Some(listed);
            }
            Seen::Icon(window, icon) => {
                self.icons.insert(*window, icon.clone());
            }
            Seen::Picture(source, picture) => {
                self.pictures.insert(source.clone(), picture.clone());
            }
        }
    }

    /// What the open tab shows.
    fn shown(&self) -> impl Iterator<Item = &Shareable> {
        self.listed
            .iter()
            .flatten()
            .filter(|listed| Tab::of(&listed.source) == self.tab)
    }

    /// The size `source` is streamed at: the one asked for, or its own where
    /// it's a smaller screen.
    fn resolution(&self, source: &Source) -> Resolution {
        let asked = self.quality.streamed().0;
        let smaller = matches!(source, Source::Display(_))
            && self
                .pictures
                .get(source)
                .is_some_and(|picture| asked.bounds().1 > picture.source.1);
        if smaller { Resolution::Source } else { asked }
    }

    /// The sound that goes with `source`: a window's program's, or all of it.
    fn audio(&self, source: &Source) -> StreamAudio {
        match source {
            _ if self.muted => StreamAudio::Off,
            Source::Window(id) if cfg!(windows) => StreamAudio::Window(*id),
            Source::Camera(_) => StreamAudio::Off,
            _ => StreamAudio::All,
        }
    }
}

/// Opens the popup, which fills as what there is to share comes in.
pub(super) fn open(app: &mut App) -> Task<Message> {
    app.call.listings += 1;
    let count = app.call.listings;
    let voice = &app.client.state().voice;
    let held = Arc::new(Mutex::new(Lists::default()));
    app.call.share = Some(Share {
        tab: Tab::default(),
        listed: None,
        icons: HashMap::new(),
        pictures: HashMap::new(),
        camera: None,
        quality: voice.quality,
        muted: voice.stream_audio == StreamAudio::Off,
        switching: voice.sharing.is_some(),
        opened: Instant::now(),
        count,
        lists: held.clone(),
    });
    app.call.popup = Some(Popup::Share);
    // Pictures as large as they show, in the window's own pixels.
    let scale = app.win.icons.scale();
    let size = picture_size(app.ctx().look.window.width);
    let pixels = |side: f32| (side * scale).round().max(1.0) as u32;
    let looks = (
        (pixels(size.width), pixels(size.height)),
        pixels(ICON),
        // As often as Discord looks, less so beside a game.
        Duration::from_secs(if games().is_empty() { 1 } else { 2 }),
    );
    Task::batch([look(count, looks, held), operation::focus(NOBODY)])
}

/// The processes that are games being played.
fn games() -> Vec<u32> {
    yapfast_core::discord::detected_processes()
}

/// Lists what there is to share, from a worker, until the popup closes.
fn look(
    count: u64,
    (picture, icon, every): ((u32, u32), u32, Duration),
    held: Arc<Mutex<Lists>>,
) -> Task<Message> {
    // The worker starts as the task runs, not as it's made.
    Task::done(held).then(move |held| {
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            let (worker, mut reports) = match Worker::glance(picture, icon, every) {
                Ok(started) => started,
                Err(error) => {
                    tracing::warn!("sharing without pictures: {error:#}");
                    let _ = sender.unbounded_send(vec![Seen::Listed(stream_worker::shareable())]);
                    return;
                }
            };
            {
                let mut lists = lists(&held);
                if lists.closed {
                    return;
                }
                lists.worker = Some(worker);
            }
            let mut any = false;
            // It ends as the popup drops the worker.
            while let Some(report) = reports.blocking_recv() {
                // What came together shows together.
                let mut seen = Vec::new();
                let mut next = Some(report);
                while let Some(report) = next {
                    if let Report::Ended { error: Some(error) } = &report {
                        tracing::warn!("no more pictures of what to share: {error}");
                    }
                    seen.extend(self::seen(report));
                    next = reports.try_recv().ok();
                }
                any |= seen.iter().any(|seen| matches!(seen, Seen::Listed(_)));
                if !seen.is_empty() && sender.unbounded_send(seen).is_err() {
                    return;
                }
            }
            if !any && !lists(&held).closed {
                let _ = sender.unbounded_send(vec![Seen::Listed(stream_worker::shareable())]);
            }
        });
        Task::run(receiver, move |seen| {
            Message::Call(Event::Share(ShareEvent::Seen(count, Arc::new(seen))))
        })
    })
}

/// What a worker's report means to the popup.
fn seen(report: Report) -> Option<Seen> {
    match report {
        Report::Shareable(listed) => Some(Seen::Listed(listed)),
        Report::Icon { id, side, bgra } => {
            Some(Seen::Icon(id, Handle::from_rgba(side, side, bgra)))
        }
        Report::Screen {
            id,
            source_width,
            source_height,
            window,
            width,
            height,
            bgra,
        } => {
            let source = if window {
                Source::Window(id)
            } else {
                Source::Display(id)
            };
            let picture = SourcePreview {
                handle: Handle::from_rgba(width, height, bgra),
                shown: (width, height),
                source: (source_width, source_height),
            };
            Some(Seen::Picture(source, picture))
        }
        _ => None,
    }
}

pub(in crate::call) fn share_event(app: &mut App, event: ShareEvent) -> Task<Message> {
    let Some(share) = &mut app.call.share else {
        return Task::none();
    };
    match event {
        ShareEvent::Seen(count, seen) => {
            // Not what an earlier popup asked for.
            if share.count == count {
                let games = games();
                for seen in seen.iter() {
                    share.take(seen, &games);
                }
            }
        }
        ShareEvent::Tab(tab) => {
            share.tab = tab;
            share.camera = None;
            // A camera is no text to read, and has no size of its own to
            // stream at.
            if tab == Tab::Devices {
                if share.quality.mode == StreamMode::Screenshare {
                    share.quality.mode = StreamMode::Gaming;
                }
                if share.quality.resolution == Resolution::Source {
                    share.quality.resolution = Resolution::P720;
                }
            }
        }
        ShareEvent::Pick(source @ Source::Camera(_)) => share.camera = Some(source),
        ShareEvent::Pick(source) => return go(app, source),
        ShareEvent::Go => {
            if let Some(camera) = share.camera.clone() {
                return go(app, camera);
            }
        }
        ShareEvent::Settings => {
            let rows = rows(share);
            let gear = app.call.spot.get();
            let over = Point::new(gear.x + gear.width, gear.y - 8.0);
            app.win.menu = Some(
                Menu::new(over, rows)
                    .width(crate::menus::MENU_NARROWEST)
                    .anchor(Anchor::BottomEnd),
            );
            return operation::focus(NOBODY);
        }
    }
    Task::none()
}

/// Shares `source` as the popup says, and closes it.
fn go(app: &mut App, source: Source) -> Task<Message> {
    let Some(share) = app.call.share.take() else {
        return Task::none();
    };
    let voice = &app.client.state().voice;
    let mut commands = Vec::new();
    let audio = share.audio(&source);
    if voice.stream_audio != audio {
        commands.push(Command::StreamAudio(audio));
    }
    let resolution = share.resolution(&source);
    if share.switching {
        let (was, now) = (voice.quality.streamed(), share.quality.streamed());
        if was.1 != now.1 {
            commands.push(Command::StreamFps(now.1));
        }
        if was.0 != now.0 {
            commands.push(Command::StreamResolution(resolution));
        }
        commands.push(Command::SwitchLive);
    } else {
        commands.push(Command::GoLive {
            quality: share.quality,
            effective_resolution: resolution,
        });
    }
    stream_worker::pick(source);
    crate::call::popups::close_popup(app);
    for command in commands {
        app.client.dispatch(Action::Voice(command));
    }
    Task::batch([app.sync(), crate::composer::refocus(app)])
}

fn mode_name(mode: StreamMode) -> &'static str {
    match mode {
        StreamMode::Gaming => i18n::later("Gaming"),
        StreamMode::Screenshare => i18n::later("Screenshare"),
        StreamMode::Custom => i18n::later("Custom"),
    }
}

fn mode_words(mode: StreamMode) -> Option<&'static str> {
    match mode {
        StreamMode::Gaming => Some(i18n::later("Smoother video")),
        StreamMode::Screenshare => Some(i18n::later("Clearer text")),
        StreamMode::Custom => None,
    }
}

fn resolution_name(resolution: Resolution) -> &'static str {
    RESOLUTIONS
        .iter()
        .find(|(each, _)| *each == resolution)
        .map_or("", |(_, label)| tr(label))
}

/// The gear's menu.
fn rows(share: &Share) -> Vec<MenuRow> {
    let quality = share.quality;
    let camera = share.tab == Tab::Devices;
    let choice = |choice, label: std::borrow::Cow<'static, str>, chosen| MenuRow {
        check: Check::Radio(chosen),
        ..MenuRow::plain(MenuAct::Share(choice), label)
    };
    let mut rows = vec![heading(tr("Stream Mode"))];
    for mode in [
        StreamMode::Gaming,
        StreamMode::Screenshare,
        StreamMode::Custom,
    ] {
        if camera && mode == StreamMode::Screenshare {
            continue;
        }
        let subtitle = mode_words(mode)
            .zip(mode.preset())
            .map(|(words, (resolution, fps))| {
                format!("{} ({}, {fps}fps)", tr(words), resolution_name(resolution)).into()
            });
        rows.push(MenuRow {
            subtitle,
            ..choice(
                Choice::Mode(mode),
                tr(mode_name(mode)).into(),
                mode == quality.mode,
            )
        });
    }
    if quality.mode == StreamMode::Custom {
        let resolutions = RESOLUTIONS
            .into_iter()
            .filter(|(resolution, _)| {
                // A size chosen before that Discord doesn't offer stays, to
                // see that it is.
                match resolution {
                    Resolution::P480 => quality.resolution == Resolution::P480,
                    Resolution::Source => !camera,
                    _ => true,
                }
            })
            .map(|(resolution, label)| {
                choice(
                    Choice::Resolution(resolution),
                    tr(label).into(),
                    resolution == quality.resolution,
                )
            })
            .collect();
        rows.push(MenuRow {
            separated: true,
            submenu: resolutions,
            ..MenuRow::plain(MenuAct::Event, tr("Screen Resolution"))
        });
        let rates = StreamQuality::FRAME_RATES
            .into_iter()
            .filter(|&fps| fps >= 15 || fps == quality.fps)
            .map(|fps| choice(Choice::Fps(fps), format!("{fps}fps").into(), fps == quality.fps))
            .collect();
        rows.push(MenuRow {
            submenu: rates,
            ..MenuRow::plain(MenuAct::Event, tr("Frame Rate"))
        });
    }
    rows.push(MenuRow {
        separated: true,
        check: Check::Box(share.muted),
        ..MenuRow::plain(MenuAct::Share(Choice::Muted), tr("Mute stream audio"))
    });
    rows.push(MenuRow {
        submenu: vec![MenuRow {
            check: Check::Box(quality.hide_preview),
            ..MenuRow::plain(MenuAct::Share(Choice::HidePreview), tr("Hide stream preview"))
        }],
        ..MenuRow::plain(MenuAct::Event, tr("Advanced"))
    });
    rows
}

/// A choice made in the gear's menu, which stays open and says so.
pub(crate) fn choose(app: &mut App, choice: Choice) -> Task<Message> {
    let Some(share) = &mut app.call.share else {
        app.win.menu = None;
        return Task::none();
    };
    let quality = &mut share.quality;
    match choice {
        Choice::Mode(mode) => quality.mode = mode,
        Choice::Resolution(resolution) => quality.resolution = resolution,
        Choice::Fps(fps) => quality.fps = fps,
        Choice::Muted => share.muted = !share.muted,
        Choice::HidePreview => quality.hide_preview = !quality.hide_preview,
    }
    let rows = rows(share);
    if let Some(menu) = &mut app.win.menu {
        menu.renew(rows);
    }
    Task::none()
}

/// The popup's width in a window with `room` across, its edge not counted.
fn width(room: f32) -> f32 {
    (room - 2.0 * ROOM - 2.0).clamp(300.0, WIDEST)
}

/// The size of a tile's picture in a window with `room` across.
fn picture_size(room: f32) -> Size {
    let wide = ((width(room) - 2.0 * SIDE - GUTTER - ACROSS) / 2.0)
        .floor()
        .min(PICTURE);
    Size::new(wide, (wide * 9.0 / 16.0).round())
}

/// The popup over the dimmed window.
pub(super) fn popup<'a>(ctx: Ctx<'a>, share: &'a Share) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let room = ctx.look.window;
    let ground = theme.ink(0x242429, 0x0a0a0c);
    // Discord measures from the window's own top, its bar and all, and keeps
    // the popup in the middle of it, clear of the bar.
    let bar = if ctx.own_title_bar {
        crate::window_bar::HEIGHT
    } else {
        0.0
    };
    let tall = (room.height + bar - 80.0)
        .min(room.height - bar - 2.0 * ROOM - OVER - UNDER - 2.0)
        .clamp(220.0, TALLEST);
    let size = picture_size(room.width);
    let shown: Element<'a, Message> = if share.listed.is_none() {
        container(crate::widgets::cubes::cubes(hex(0x7487f8), share.opened))
            .center(Length::Fill)
            .into()
    } else if share.tab == Tab::Devices && share.shown().next().is_none() {
        no_devices(ctx)
    } else {
        tiles(ctx, share, size)
    };
    let inside = column![
        container(tabs(ctx, share.tab)).padding([UNDER, SIDE]),
        container(shown).width(Length::Fill).height(Length::Fill),
        footer(ctx, share),
    ]
    .width(Length::Fill)
    .height(tall);
    let edge = theme.border_subtle();
    let card = container(inside)
        .padding(Padding {
            top: 1.0 + OVER,
            right: 1.0,
            bottom: 1.0 + UNDER,
            left: 1.0,
        })
        .width(width(room.width) + 2.0)
        .style(move |_| container::Style {
            border: Border {
                color: edge,
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: Shadow {
                color: Color {
                    a: 0.24,
                    ..Color::BLACK
                },
                offset: Vector::new(0.0, 12.0),
                blur_radius: 24.0,
            },
            ..fill(ground)
        });
    opaque(stack![
        controls::dimmed(Message::Call(Event::Close), controls::DIM),
        container(crate::widgets::motion::grow(opaque(card)))
            .padding(Padding::ZERO.bottom(bar))
            .center(Length::Fill)
    ])
}

/// The tabs, in one bar.
fn tabs<'a>(ctx: Ctx<'a>, open: Tab) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let (chosen, lit) = (theme.ink(0x242429, 0x0a0a0c), theme.grey(0x1f, 0x1f));
    let (strong, still) = (theme.strong(), theme.secondary);
    let mut options = row![].spacing(4);
    for (tab, label, icon) in Tab::ALL {
        let on = tab == open;
        let face = row![
            ctx.look.glyph(icon, 16, still),
            text(tr(label))
                .size(14)
                .line_height(1.0)
                .font(MEDIUM)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        options = options.push(
            button(container(face).center(Length::Fill))
                .padding(0)
                .width(Length::Fill)
                .height(Length::Fill)
                .on_press(Message::Call(Event::Share(ShareEvent::Tab(tab))))
                .style(move |_, status| button::Style {
                    background: if on {
                        Some(chosen.into())
                    } else {
                        controls::lights(status).then(|| lit.into())
                    },
                    text_color: if on { strong } else { still },
                    border: round(8),
                    ..Default::default()
                }),
        );
    }
    let ground = theme.ink(0x121214, 0x000000);
    container(options)
        .padding(4)
        .width(Length::Fill)
        .height(40)
        .style(move |_| rounded(ground, 12))
        .into()
}

/// The open tab's tiles, two side by side.
fn tiles<'a>(ctx: Ctx<'a>, share: &'a Share, size: Size) -> Element<'a, Message> {
    let shown: Vec<&Shareable> = share.shown().collect();
    // Each tile has its ring's room round its picture.
    let mut lines = column![].spacing(DOWN - RING).padding(Padding {
        top: 8.0 - RING,
        right: SIDE + GUTTER - RING,
        bottom: 0.0,
        left: SIDE - RING,
    });
    for pair in shown.chunks(2) {
        let mut line = row![].spacing(ACROSS - 2.0 * RING);
        for listed in pair {
            line = line.push(tile(ctx, share, listed, size));
        }
        lines = lines.push(line);
    }
    scroll_view(lines)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(crate::style::thick_scrollbar(ctx.look.theme).always())
        .into()
}

/// A screen, window or camera: its picture over its name. Under the pointer
/// it's dimmed, with what a click does on it.
fn tile<'a>(
    ctx: Ctx<'a>,
    share: &'a Share,
    listed: &'a Shareable,
    size: Size,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let source = &listed.source;
    let camera = matches!(source, Source::Camera(_));
    let picture: Element<'a, Message> = match share.pictures.get(source) {
        Some(picture) => {
            let scale = ctx.look.icons.scale();
            let of = Size::new(
                (picture.shown.0 as f32 / scale).min(size.width),
                (picture.shown.1 as f32 / scale).min(size.height),
            );
            // Where it reaches the corners it's round as they are.
            let round = size.width - of.width < 8.0 && size.height - of.height < 8.0;
            Pic::new(picture.handle.clone(), of)
                .radius(if round { 8.0 } else { 0.0 })
                .into()
        }
        None if camera => ctx.look.glyph(Icon::Video, 40, theme.muted).into(),
        None => Space::new().into(),
    };
    let framed = |inside: Element<'a, Message>, ring: Option<Color>, ground: Color| {
        container(
            container(inside)
                .center(Length::Fill)
                .style(move |_| rounded(ground, 8)),
        )
        .padding(RING)
        .width(size.width + 2.0 * RING)
        .height(size.height + 2.0 * RING)
        .style(move |_| container::Style {
            border: Border {
                color: ring.unwrap_or(Color::TRANSPARENT),
                width: if ring.is_some() { 2.0 } else { 0.0 },
                radius: 12.0.into(),
            },
            ..Default::default()
        })
    };
    let icon: Element<'a, Message> = match source {
        Source::Window(id) => match share.icons.get(id) {
            Some(icon) => Pic::square(icon.clone(), ICON).radius(2.0).into(),
            None => ctx.look.glyph(Icon::Browser, 16, theme.secondary).into(),
        },
        Source::Camera(_) => ctx.look.glyph(Icon::Video, 16, theme.secondary).into(),
        _ => ctx.look.glyph(Icon::Screen, 16, theme.secondary).into(),
    };
    let name = row![
        icon,
        crate::elide::elide(listed.title.as_str())
            .size(14)
            .line_height(NAME)
            .font(MEDIUM)
            .color(theme.text),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .height(NAME);
    let chosen = share.camera.as_ref() == Some(source);
    let ring = chosen.then_some(theme.accent);
    let base = column![
        framed(picture, ring, Color::BLACK),
        container(name)
            .padding([0.0, RING])
            .width(size.width + 2.0 * RING),
    ]
    .spacing(8.0 - RING);
    let does = if camera {
        tr("Select")
    } else {
        tr("Share Screen")
    };
    let says = container(
        text(does)
            .size(14)
            .line_height(iced::Pixels(18.0))
            .font(MEDIUM)
            .color(Color::BLACK)
            .wrapping(text::Wrapping::None),
    )
    .padding([12, 24])
    .style(|_| rounded(Color::WHITE, 8));
    let over = framed(
        says.into(),
        Some(ring.unwrap_or(theme.grey(0x33, 0x3d))),
        Color {
            a: 0.4,
            ..Color::BLACK
        },
    );
    let base = button(base)
        .padding(0)
        .on_press(Message::Call(Event::Share(ShareEvent::Pick(source.clone()))))
        .style(|_, _| button::Style::default());
    iced::widget::hover(base, over)
}

/// The Devices tab without any.
fn no_devices<'a>(ctx: Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let words = column![
        ctx.look.glyph(Icon::Video, 24, theme.muted),
        Space::new().height(16),
        text(tr("You don\u{2019}t have any Capture Devices available."))
            .size(18)
            .font(MEDIUM)
            .color(theme.strong()),
        Space::new().height(8),
        text(tr(
            "In the future, you can use this tab to share from specific devices like your Camera."
        ))
        .size(14)
        .font(MEDIUM)
        .color(theme.secondary),
    ]
    .align_x(Alignment::Center);
    container(words).center(Length::Fill).into()
}

/// What the stream will be like, and the buttons.
fn footer<'a>(ctx: Ctx<'a>, share: &'a Share) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let mut buttons = row![].spacing(8);
    if share.tab == Tab::Devices {
        let go = share
            .camera
            .is_some()
            .then_some(Message::Call(Event::Share(ShareEvent::Go)));
        buttons = buttons.push(
            container(controls::action(theme, tr("Stream"), controls::Kind::Primary, go).wide(40.0))
                .width(100),
        );
    }
    let (rest, lit, edge) = (
        theme.grey(0x1f, 0x1f),
        theme.grey(0x29, 0x33),
        theme.border_muted(),
    );
    let gear = button(
        container(ctx.look.glyph(Icon::Settings, 20, theme.strong())).center(Length::Fill),
    )
    .padding(0)
    .width(40)
    .height(40)
    .on_press(Message::Call(Event::Share(ShareEvent::Settings)))
    .style(move |_, status| button::Style {
        background: Some(if controls::lights(status) { lit } else { rest }.into()),
        border: Border {
            color: edge,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    });
    buttons = buttons.push(ctx.spot(gear));
    let line = row![
        container(summary(ctx, share))
            .width(Length::Fill)
            .height(40)
            .align_y(Alignment::Center)
            .clip(true),
        buttons,
    ]
    .spacing(32);
    container(line)
        .padding(Padding {
            top: UNDER,
            right: SIDE,
            bottom: 0.0,
            left: SIDE,
        })
        .into()
}

/// The mode, or the camera chosen, over the size and rate.
fn summary<'a>(ctx: Ctx<'a>, share: &'a Share) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let mode = share.quality.mode;
    let (resolution, fps) = share.quality.streamed();
    let small = |words: std::borrow::Cow<'a, str>, ink: Color| -> Element<'a, Message> {
        text(words)
            .size(12)
            .line_height(iced::Pixels(16.0))
            .font(MEDIUM)
            .color(ink)
            .wrapping(text::Wrapping::None)
            .into()
    };
    let dot = || small("\u{2022}".into(), theme.grey(0x1f, 0x1f));
    let marked = |icon, ink, words: &'static str| {
        row![ctx.look.glyph(icon, 12, ink), small(words.into(), theme.muted)]
            .spacing(4)
            .align_y(Alignment::Center)
    };
    let camera = share
        .camera
        .as_ref()
        .and_then(|camera| share.shown().find(|listed| listed.source == *camera));
    let mut details = row![].spacing(8).align_y(Alignment::Center);
    if camera.is_some() {
        details = details
            .push(marked(Icon::Settings, theme.muted, tr(mode_name(mode))))
            .push(dot());
    } else if let Some(words) = mode_words(mode) {
        details = details.push(small(tr(words).into(), theme.muted));
    }
    details = details
        .push(dot())
        .push(small(resolution_name(resolution).into(), theme.muted))
        .push(dot())
        .push(small(format!("{fps}fps").into(), theme.muted));
    if share.muted {
        details = details.push(dot()).push(marked(
            Icon::VolumeOff,
            theme.ink(0xf57976, 0xf57976),
            tr("Stream Muted"),
        ));
    }
    let name = crate::elide::elide(match camera {
        Some(camera) => camera.title.as_str(),
        None => tr(mode_name(mode)),
    })
    .size(16)
    .line_height(20.0)
    .font(SEMIBOLD)
    .color(theme.strong());
    let words = column![name, details].spacing(2);
    if camera.is_none() {
        return words.into();
    }
    let ground = theme.grey(0x1f, 0x1f);
    let arrow = container(ctx.look.glyph(Icon::ScreenShare, 24, theme.muted))
        .center(40)
        .style(move |_| rounded(ground, 8));
    row![arrow, words]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, program: &str, process: u32) -> Shareable {
        Shareable {
            source: Source::Window(id),
            title: format!("Window {id}"),
            program: Some(program.into()),
            process: Some(process),
        }
    }

    pub(in crate::call) fn empty(quality: StreamQuality) -> Share {
        Share {
            tab: Tab::default(),
            listed: None,
            icons: HashMap::new(),
            pictures: HashMap::new(),
            camera: None,
            quality,
            muted: false,
            switching: false,
            opened: Instant::now(),
            count: 0,
            lists: Arc::default(),
        }
    }

    #[test]
    fn games_come_first_then_browsers_and_this_app_last() {
        let mut share = empty(StreamQuality::default());
        let own = std::process::id();
        let listed = vec![
            window(1, "gabbro.exe", own),
            window(2, "notes.exe", 20),
            window(3, "chrome.exe", 30),
            window(4, "cs2.exe", 40),
            window(5, "paint.exe", 50),
        ];
        share.take(&Seen::Listed(listed), &[40]);
        let order: Vec<Source> = share.shown().map(|listed| listed.source.clone()).collect();
        assert_eq!(order, [4, 3, 2, 5, 1].map(Source::Window));
    }

    #[test]
    fn what_goes_takes_its_picture_and_icon_along() {
        let mut share = empty(StreamQuality::default());
        let dot = || Handle::from_rgba(1, 1, vec![0; 4]);
        share.take(
            &Seen::Listed(vec![window(1, "a.exe", 1), window(2, "b.exe", 2)]),
            &[],
        );
        for id in [1, 2] {
            share.take(&Seen::Icon(id, dot()), &[]);
            let picture = SourcePreview {
                handle: dot(),
                shown: (1, 1),
                source: (1, 1),
            };
            share.take(&Seen::Picture(Source::Window(id), picture), &[]);
        }
        share.take(&Seen::Listed(vec![window(2, "b.exe", 2)]), &[]);
        assert_eq!((share.icons.len(), share.pictures.len()), (1, 1));
        assert!(share.icons.contains_key(&2));
    }

    #[test]
    fn a_screen_is_never_streamed_larger_than_it_is() {
        let mut share = empty(StreamQuality {
            resolution: Resolution::P1440,
            ..StreamQuality::default()
        });
        let screen = Source::Display(0);
        assert_eq!(share.resolution(&screen), Resolution::P1440);
        share.take(
            &Seen::Picture(
                screen.clone(),
                SourcePreview {
                    handle: Handle::from_rgba(1, 1, vec![0; 4]),
                    shown: (1, 1),
                    source: (1920, 1080),
                },
            ),
            &[],
        );
        assert_eq!(share.resolution(&screen), Resolution::Source);
        share.quality.resolution = Resolution::P1080;
        assert_eq!(share.resolution(&screen), Resolution::P1080);
        // A mode's own size counts, not the one chosen beside it.
        share.quality.mode = StreamMode::Gaming;
        assert_eq!(share.resolution(&screen), Resolution::Source);
        assert_eq!(share.resolution(&Source::Window(3)), Resolution::P1440);
    }

    #[test]
    fn a_windows_sound_is_its_own_and_a_screens_is_everything() {
        let mut share = empty(StreamQuality::default());
        let window = Source::Window(9);
        assert_eq!(
            share.audio(&window),
            if cfg!(windows) {
                StreamAudio::Window(9)
            } else {
                StreamAudio::All
            }
        );
        assert_eq!(share.audio(&Source::Display(0)), StreamAudio::All);
        share.muted = true;
        assert_eq!(share.audio(&window), StreamAudio::Off);
        assert_eq!(share.audio(&Source::Display(0)), StreamAudio::Off);
    }

    #[test]
    fn two_pictures_fill_the_popup_as_in_discord() {
        assert_eq!(width(1920.0), 958.0);
        assert_eq!(picture_size(1920.0), Size::new(439.0, 247.0));
        // Narrower, they shrink with it.
        let narrow = picture_size(800.0);
        assert!(narrow.width < 400.0 && 2.0 * narrow.width + 80.0 <= width(800.0));
    }
}
