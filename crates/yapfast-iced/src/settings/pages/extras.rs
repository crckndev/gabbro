//! Plugins: what Vencord adds to Discord, built into Gabbro, each a card
//! with a switch, two to a row; and the features other settings hold that
//! Vencord has as plugins, whose switches are those settings' own.

use iced::{
    Alignment, Element, Length, Padding,
    widget::{Space, button, column, container, row, text},
};
use yapfast_core::i18n::{self, later, tr};

use super::Pref;
use crate::{
    app::Message,
    controls::{self, Kind, action},
    ctx::Cx,
    extras::{self, Extra},
    fonts::SEMIBOLD,
    form,
    layout::{Animate, Layout},
    pictures::Icon,
    settings::{Event, Page, Settings, appearance},
};

/// What the page does.
#[derive(Clone, Debug)]
pub enum ExtrasEvent {
    Find(String),
    Show(Which),
    Set(Extra, bool),
    /// A card's cog: its choices open under it, or close.
    Options(&'static str),
    Log(LogChoice, bool),
    /// The message log is emptied, everywhere.
    ClearLog,
    /// The log's own window opens.
    OpenLog,
}

/// Which cards show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    All,
    On,
    Off,
}

/// A choice of the message logger's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogChoice {
    Deletes,
    Edits,
    Saved,
    IgnoreOwn,
    IgnoreBots,
    Pings,
    Ground,
}

/// What the page keeps while Settings is open.
#[derive(Clone, Debug, Default)]
pub struct ExtrasPage {
    query: String,
    which: Which,
    options: Option<&'static str>,
    cleared: bool,
}

/// The search field.
pub const FIELD: &str = "extras-search";

/// A feature another setting holds that Vencord has as a plugin.
struct Native {
    name: &'static str,
    words: &'static str,
    on: fn(&Layout) -> bool,
    /// What its switch sends; `None` for one that is always on.
    turn: Option<fn(bool) -> Event>,
}

fn always(_: &Layout) -> bool {
    true
}

const NATIVES: &[Native] = &[
    Native {
        name: later("AlwaysAnimate"),
        words: later("GIFs, emoji and stickers always move, not only under the pointer."),
        on: |layout| layout.prefs.animate == Animate::Always,
        turn: Some(|on| Event::Pref(Pref::Animate(usize::from(on)))),
    },
    Native {
        name: later("AlwaysTrust"),
        words: later("Links open without the untrusted site question."),
        on: always,
        turn: None,
    },
    Native {
        name: later("ClearURLs"),
        words: later("Takes tracking out of the links you send."),
        on: |layout| layout.prefs.strip_tracking.unwrap_or(true),
        turn: Some(|on| Event::Pref(Pref::StripTracking(on))),
    },
    Native {
        name: later("ForceOwnerCrown"),
        words: later("The owner's crown shows in the member list of big servers too."),
        on: always,
        turn: None,
    },
    Native {
        name: later("FriendsSince"),
        words: later("Shows since when you've been friends, on their profile."),
        on: always,
        turn: None,
    },
    Native {
        name: later("GifPaste"),
        words: later("Shift-click a GIF to put its link in your message rather than send it."),
        on: always,
        turn: None,
    },
    Native {
        name: later("NoBlockedMessages"),
        words: later("Hides messages from people you blocked, without a trace."),
        on: |layout| layout.hide_blocked,
        turn: Some(|on| Event::Pref(Pref::HideBlocked(on))),
    },
    Native {
        name: later("NoReplyMention"),
        words: later("Your replies don't ping people unless you turn that on for one."),
        on: |layout| layout.prefs.reply_ping == Some(false),
        turn: Some(|on| Event::Pref(Pref::ReplyPing(!on))),
    },
    Native {
        name: later("NoTrack"),
        words: later("Nothing you do is sent to Discord's analytics, and no crash reports."),
        on: always,
        turn: None,
    },
    Native {
        name: later("PeekChannels"),
        words: later("Hold Alt over a channel to read it without opening it."),
        on: |layout| layout.peek_channels,
        turn: Some(|on| Event::Pref(Pref::PeekChannels(on))),
    },
    Native {
        name: later("PinDMs"),
        words: later("Pin a DM to the top of the list from its menu."),
        on: always,
        turn: None,
    },
    Native {
        name: later("PlatformIndicators"),
        words: later("A phone in place of the dot of someone who's only on their phone."),
        on: always,
        turn: None,
    },
    Native {
        name: later("PreviewMessage"),
        words: later("Preview Formatting in the + menu shows your message before you send it."),
        on: always,
        turn: None,
    },
    Native {
        name: later("ShowConnections"),
        words: later("Shows people's connected accounts on their small profile."),
        on: |layout| layout.prefs.card_connections,
        turn: Some(|on| Event::Theme(appearance::Event::CardConnections(on))),
    },
    Native {
        name: later("ShowHiddenChannels"),
        words: later("Lists the channels you can't open, with a lock."),
        on: |layout| layout.prefs.show_hidden_channels,
        turn: Some(|on| Event::Pref(Pref::ShowHiddenChannels(on))),
    },
    Native {
        name: later("SilentTyping"),
        words: later("Nobody sees that you're typing."),
        on: |layout| layout.prefs.share_typing == Some(false),
        turn: Some(|on| Event::Pref(Pref::ShareTyping(!on))),
    },
    Native {
        name: later("VoiceMessageSpeed"),
        words: later("A speed button on voice messages."),
        on: always,
        turn: None,
    },
    Native {
        name: later("VolumeBooster"),
        words: later("Turns people and streams up to 400% rather than 200%."),
        on: always,
        turn: None,
    },
];

impl Settings {
    pub(in crate::settings) fn extras_event(&mut self, event: ExtrasEvent, cx: &mut Cx<'_>) {
        match event {
            ExtrasEvent::Find(query) => self.extras.query = query,
            ExtrasEvent::Show(which) => self.extras.which = which,
            ExtrasEvent::Options(key) => {
                self.extras.options = (self.extras.options != Some(key)).then_some(key);
                self.extras.cleared = false;
            }
            ExtrasEvent::Set(extra, on) => {
                cx.layout.extras.set(extra, on);
                keep(cx);
            }
            ExtrasEvent::Log(choice, on) => {
                let extras = &mut cx.layout.extras;
                match choice {
                    LogChoice::Deletes => extras.log.deletes = on,
                    LogChoice::Edits => extras.log.edits = on,
                    LogChoice::Saved => extras.log.saved = on,
                    LogChoice::IgnoreOwn => extras.log.ignore_own = on,
                    LogChoice::IgnoreBots => extras.log.ignore_bots = on,
                    LogChoice::Pings => extras.log.pings = on,
                    LogChoice::Ground => extras.log_ground = on,
                }
                keep(cx);
            }
            // The window's own (`App::settings_event`).
            ExtrasEvent::OpenLog => {}
            ExtrasEvent::ClearLog => {
                yapfast_core::message_log::clear_all();
                self.extras.cleared = true;
                cx.touch();
            }
        }
    }
}

/// Keeps which are on, and has them start or stop.
pub fn keep(cx: &mut Cx<'_>) {
    cx.keep("extras", &cx.layout.extras);
    cx.layout.extras.apply(cx.client.root());
    cx.client.early_history = cx.layout.extras.on(extras::BACKREADING);
    let flags = cx.layout.extras.flags();
    cx.dispatch(yapfast_core::application::Action::Extras(flags));
}

fn sent(event: ExtrasEvent) -> Message {
    crate::app::settings(Event::Extras(event))
}

/// A card's height: its name's line and two of what it does.
const CARD: f32 = 100.0;

/// What one card shows.
struct Shown {
    key: &'static str,
    name: &'static str,
    words: &'static str,
    on: bool,
    turn: Option<Message>,
    options: bool,
}

impl<'a> Page<'a> {
    pub(in crate::settings) fn extras_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let page = &self.s.extras;
        let chosen = &self.cx.layout.extras;
        let mut cards: Vec<Shown> = extras::ALL
            .iter()
            .map(|extra| {
                let on = chosen.on(*extra);
                Shown {
                    key: extra.key,
                    name: tr(extra.name),
                    words: tr(extra.words),
                    on,
                    turn: Some(sent(ExtrasEvent::Set(*extra, !on))),
                    options: *extra == extras::MESSAGE_LOGGER,
                }
            })
            .chain(NATIVES.iter().map(|native| {
                let on = (native.on)(self.cx.layout);
                Shown {
                    key: native.name,
                    name: tr(native.name),
                    words: tr(native.words),
                    on,
                    turn: native
                        .turn
                        .map(|turn| crate::app::settings(turn(!on))),
                    options: false,
                }
            }))
            .collect();
        // The message logger first, then by name.
        cards[1..].sort_by_key(|card| card.name.to_lowercase());
        let on = cards.iter().filter(|card| card.on).count();
        let all = cards.len();
        let query = page.query.trim().to_lowercase();
        cards.retain(|card| {
            let found = query.is_empty()
                || card.name.to_lowercase().contains(&query)
                || card.words.to_lowercase().contains(&query);
            found
                && match page.which {
                    Which::All => true,
                    Which::On => card.on,
                    Which::Off => !card.on,
                }
        });
        let find = iced::widget::stack![
            controls::field(theme, FIELD, tr("Search for a plugin"), &page.query, false, true)
                .padding(Padding {
                    top: 10.0,
                    right: 12.0,
                    bottom: 10.0,
                    left: 36.0,
                })
                .on_input(|query| sent(ExtrasEvent::Find(query))),
            container(look.glyph(Icon::Search, 16, theme.secondary))
                .padding(Padding::ZERO.left(12).top(12)),
        ];
        let choice = |which: Which, words: &'static str| {
            let here = page.which == which;
            let (rest, lit) = (
                here.then(|| theme.grey(0x33, 0x33)),
                theme.grey(0x1f, 0x1f),
            );
            button(
                container(
                    text(tr(words))
                        .size(14)
                        .font(crate::fonts::MEDIUM)
                        .color(if here { theme.strong() } else { theme.secondary }),
                )
                .center_y(Length::Fill),
            )
            .padding([0, 12])
            .height(40)
            .style(controls::lit_style(rest, lit, 8.0))
            .on_press(sent(ExtrasEvent::Show(which)))
        };
        let head = column![
            text(i18n::fill(
                tr("Built into the app, so nothing is downloaded. {} of {} are on."),
                &[&on, &all],
            ))
            .size(14)
            .color(theme.secondary),
            row![
                container(find).width(Length::Fill),
                choice(Which::All, later("All")),
                choice(Which::On, later("On")),
                choice(Which::Off, later("Off")),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(16);
        let mut list = column![].spacing(12).width(Length::Fill);
        let mut cards = cards.into_iter().peekable();
        if cards.peek().is_none() {
            list = list.push(form::note(theme, tr("No plugins match.")));
        }
        while let Some(first) = cards.next() {
            let second = cards.next();
            let opens = [Some(&first), second.as_ref()]
                .into_iter()
                .flatten()
                .any(|card| card.options && page.options == Some(card.key));
            list = list.push(
                row![
                    self.extra_card(first),
                    second.map_or_else(
                        || Element::from(Space::new().width(Length::Fill)),
                        |card| self.extra_card(card),
                    ),
                ]
                .spacing(12),
            );
            if opens {
                list = list.push(self.log_options());
            }
        }
        form::page([head.into(), list.into()])
    }

    fn extra_card(self, card: Shown) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let mut head = row![
            container(
                text(card.name)
                    .size(16)
                    .font(SEMIBOLD)
                    .color(theme.strong())
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if card.options {
            head = head.push(
                look.icon_button(
                    Icon::Settings,
                    tr("Options"),
                    sent(ExtrasEvent::Options(card.key)),
                )
                .size(24.0, 18)
                .ink(theme.secondary),
            );
        }
        head = head.push(match card.turn {
            Some(turn) => form::toggle(theme, card.on, Some(turn)),
            None => text(tr("Always on"))
                .size(12)
                .font(crate::fonts::MEDIUM)
                .color(theme.muted)
                .into(),
        });
        let (ground, line) = (theme.surface_higher(), theme.border_subtle());
        container(
            column![
                container(head).height(24).center_y(24),
                text(card.words)
                    .size(14)
                    .line_height(iced::Pixels(18.0))
                    .color(theme.secondary)
            ]
            .spacing(8),
        )
        .padding(16)
        .width(Length::Fill)
        .height(CARD)
        .clip(true)
        .style(move |_| crate::style::outlined(ground, line, 8.0))
        .into()
    }

    /// The message logger's choices, under its card.
    fn log_options(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let extras = &self.cx.layout.extras;
        let log = extras.log;
        let choice = |words: &'static str, on: bool, choice: LogChoice| {
            Element::from(
                row![
                    text(tr(words)).size(14).color(theme.text).width(Length::Fill),
                    form::toggle(theme, on, Some(sent(ExtrasEvent::Log(choice, !on)))),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
        };
        let empty = action(
            theme,
            if self.s.extras.cleared {
                tr("Emptied")
            } else {
                tr("Empty the Whole Log")
            },
            Kind::Danger,
            (!self.s.extras.cleared).then(|| sent(ExtrasEvent::ClearLog)),
        )
        .small();
        let (ground, line) = (theme.surface_higher(), theme.border_subtle());
        container(
            column![
                choice(later("Keep deleted messages"), log.deletes, LogChoice::Deletes),
                choice(later("Keep what edited messages said"), log.edits, LogChoice::Edits),
                choice(
                    later("Still there after a restart (kept on this PC only)"),
                    log.saved,
                    LogChoice::Saved,
                ),
                choice(
                    later("Red background instead of red words"),
                    extras.log_ground,
                    LogChoice::Ground,
                ),
                choice(
                    later("Tell me when a message that pinged me is deleted"),
                    log.pings,
                    LogChoice::Pings,
                ),
                choice(later("Leave out your own messages"), log.ignore_own, LogChoice::IgnoreOwn),
                choice(later("Leave out bots"), log.ignore_bots, LogChoice::IgnoreBots),
                row![
                    action(
                        theme,
                        tr("Open the Log"),
                        Kind::Primary,
                        Some(sent(ExtrasEvent::OpenLog)),
                    )
                    .small(),
                    empty,
                ]
                .spacing(8),
            ]
            .spacing(12),
        )
        .padding(16)
        .width(Length::Fill)
        .style(move |_| crate::style::outlined(ground, line, 8.0))
        .into()
    }
}
