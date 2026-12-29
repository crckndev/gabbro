//! The account's popover, with its Discord look, and the custom status's
//! dialog. The popover opens over the account card when its picture or name
//! is clicked: the account as Discord's own card shows it, Edit Profile,
//! the Discord status to choose, the custom status, Copy User ID and User
//! Settings. With Discord accounts linked, Switch Accounts shows too: its
//! list opens beside the card, to choose the account to use or go on to
//! Manage Accounts (`accounts`). The dialog sets the custom status: an emoji
//! from the picker, words, and when it clears.

use std::sync::Arc;

use iced::{
    Alignment, Element, Length, Padding, Point, Task,
    widget::{Space, button, column, container, mouse_area, opaque, operation, row, stack, text},
};
use yapfast_core::{
    application::{Action, AppState, ClearAfter},
    chat::{AccountPresence, Activities, DiscordAccount},
    i18n::{self, later, tr},
};

use crate::{
    app::{App, Message},
    controls::{self, Check, Item, Kind, Light, action, placed},
    ctx::{Ctx, Cx, Focus, Request},
    dialog::dialog,
    fonts::BOLD,
    form,
    people::StatusInk,
    pictures::{Icon, Mark},
    style::{corners, hex, rounded},
    theme::rgb,
    widgets::{Anchor, Pic, Place},
};

/// The popover's width, its banner's height, its rows' and its status
/// dot's, the dialog's width, and its field's id.
const POPOVER: f32 = 300.0;
const BANNER: f32 = 80.0;
const ROW: f32 = 40.0;
const DOT: f32 = 20.0;
const DIALOG: f32 = 460.0;
/// The accounts' list's width, the gap between it and the card, how far the
/// card goes on past its rows (its padding and their group's), and how long
/// the list stays open after the pointer leaves both the row and the list.
const FLYOUT: f32 = 220.0;
/// The statuses' menu, and a row of the popover's blocks with the line and
/// room between two.
const FLYOUT_STATUS: f32 = 300.0;
/// How long a status may last, in minutes, or until changed.
const TIMES: [(&str, u32); 6] = [
    (later("For 15 Minutes"), 15),
    (later("For 1 Hour"), 60),
    (later("For 8 Hours"), 8 * 60),
    (later("For 24 Hours"), 24 * 60),
    (later("For 3 Days"), 3 * 24 * 60),
    (later("Forever"), 0),
];
const MENU_ROW: f32 = 32.0;
const MENU_GAP: f32 = 17.0;
const FLYOUT_GAP: f32 = 4.0;
const FLYOUT_REACH: f32 = 24.0;
const FLYOUT_CLOSE_DELAY: std::time::Duration = std::time::Duration::from_millis(180);
pub const FIELD: &str = "status-text";
/// What Clear After offers, as minutes where it's a time.
const CLEAR: [&str; 5] = [
    later("Never"),
    later("30 min"),
    later("1 hour"),
    later("4 hours"),
    later("Today"),
];
/// Discord's statuses, their labels and descriptions.
const STATUSES: [(AccountPresence, &str, &str); 4] = [
    (AccountPresence::Online, later("Online"), ""),
    (AccountPresence::Idle, later("Idle"), ""),
    (
        AccountPresence::DoNotDisturb,
        later("Do Not Disturb"),
        later("You will not receive desktop notifications"),
    ),
    (
        AccountPresence::Invisible,
        later("Invisible"),
        later("You will appear offline"),
    ),
];

pub fn presence_label(status: AccountPresence) -> &'static str {
    STATUSES
        .iter()
        .find(|(key, ..)| *key == status)
        .map_or("Online", |(_, name, _)| name)
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The account card's picture or name: the popover opens, or closes.
    Toggle,
    Close,
    /// The status row: its choices show or go.
    Expand,
    /// The Switch Accounts row, hovered: its list opens beside the card,
    /// and closes when the pointer moves to another row, the header, or away
    /// from both the row and its list.
    Accounts,
    /// Pointer left the Switch Accounts row: close after a short grace delay
    /// unless the pointer enters the flyout.
    AccountsRowExit,
    /// Pointer entered or left the Switch Accounts flyout.
    AccountsFlyout(bool),
    /// The hover-exit grace delay elapsed for sequence `seq`.
    AccountsLeaveDue(u64),
    /// Pointer moved away from Switch Accounts onto another part of the card:
    /// close the accounts flyout immediately.
    HideAccounts,
    /// An account of that list, by id, to use.
    SwitchTo(String),
    /// Manage Accounts at the foot of that list, or the Switch Accounts row
    /// pressed, as in Discord's client: its dialog opens.
    Manage,
    Choose(AccountPresence),
    /// The same for this many minutes.
    ChooseFor(AccountPresence, u32),
    /// The pointer on one of the statuses: how long it may last opens beside
    /// it; Online has no end.
    Times(Option<AccountPresence>),
    /// The status set to end at this time has come to it.
    Ends(u64),
    EditProfile,
    /// The card's picture or name: the whole profile.
    FullProfile,
    CustomStatus,
    CopyId,
    Settings,
    // The dialog.
    Text(String),
    /// The emoji's button, where it was pressed.
    Emoji,
    RemoveEmoji,
    ClearAfter(usize),
    Save,
    Clear,
    Cancel,
}

fn message(event: Event) -> Message {
    Message::Status(event)
}

/// The popover, while it's open.
#[derive(Default)]
pub struct AccountPopover {
    expanded: bool,
    /// The status whose lengths of time show beside it.
    timed: Option<AccountPresence>,
    /// The list of accounts is open beside the card.
    pub switching: bool,
    switch_row_pointed: bool,
    switch_flyout_pointed: bool,
}

/// The popover and the dialog, while each is open.
#[derive(Default)]
pub struct Status {
    pub popover: Option<AccountPopover>,
    pub draft: Option<Draft>,
    /// When the status is to end by itself, whose timer runs.
    ends: Option<u64>,
    // Pending leave events can outlive a closed popover.
    switch_seq: u64,
}

/// What the dialog holds while it's open: the core keeps only its saving.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub text: String,
    /// A Unicode emoji, or a custom one's `name:id`, as the picker gives it.
    pub emoji: Option<String>,
    pub clear: usize,
}

impl Status {
    /// What's done in the popover and the dialog; User Settings and the
    /// emoji's button are the root's (`App::status_event`).
    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        let before = self.popover_shape();
        let was_open = self.popover.is_some();
        let task = self.update_inner(event, cx);
        if was_open && self.popover.is_none() {
            // The account's own card let go of its effect and frame pictures
            // with the popover; its profile stays for the next opening.
            cx.dispatch(Action::CloseOwnProfile);
        }
        if self.popover_shape() != before {
            // The popover opened, closed, or grew or shrank in place over
            // the account card: a few frames redraw the window whole, so
            // none of where it was drawn before stays on screen.
            iced_tiny_skia::redraw_whole(3);
        }
        task
    }

    /// Whether the popover is open, its statuses listed and its accounts.
    fn popover_shape(&self) -> Option<(bool, bool)> {
        self.popover
            .as_ref()
            .map(|popover| (popover.expanded, popover.switching))
    }

    fn update_inner(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        match event {
            Event::Toggle => {
                if self.popover.take().is_none() {
                    self.popover = Some(AccountPopover::default());
                    cx.dispatch(Action::LoadOwnProfile);
                }
            }
            Event::Close => self.popover = None,
            Event::Expand => {
                if let Some(popover) = &mut self.popover {
                    popover.expanded = true;
                    popover.timed = None;
                    popover.switching = false;
                    popover.switch_row_pointed = true;
                    popover.switch_flyout_pointed = false;
                    self.switch_seq = self.switch_seq.wrapping_add(1);
                }
                return Task::none();
            }
            Event::Accounts => {
                if let Some(popover) = &mut self.popover {
                    popover.switching = true;
                    popover.expanded = false;
                    popover.switch_row_pointed = true;
                    self.switch_seq = self.switch_seq.wrapping_add(1);
                }
                return Task::none();
            }
            Event::AccountsRowExit => {
                if let Some(popover) = &mut self.popover {
                    popover.switch_row_pointed = false;
                    self.switch_seq = self.switch_seq.wrapping_add(1);
                    if (popover.switching || popover.expanded) && !popover.switch_flyout_pointed {
                        return crate::after(
                            FLYOUT_CLOSE_DELAY,
                            message(Event::AccountsLeaveDue(self.switch_seq)),
                        );
                    }
                }
                return Task::none();
            }
            Event::AccountsFlyout(entered) => {
                if let Some(popover) = &mut self.popover {
                    popover.switch_flyout_pointed = entered;
                    self.switch_seq = self.switch_seq.wrapping_add(1);
                    if !entered
                        && (popover.switching || popover.expanded)
                        && !popover.switch_row_pointed
                    {
                        return crate::after(
                            FLYOUT_CLOSE_DELAY,
                            message(Event::AccountsLeaveDue(self.switch_seq)),
                        );
                    }
                }
                return Task::none();
            }
            Event::AccountsLeaveDue(seq) => {
                if let Some(popover) = &mut self.popover
                    && self.switch_seq == seq
                    && !popover.switch_row_pointed
                    && !popover.switch_flyout_pointed
                {
                    popover.expanded = false;
                    popover.switching = false;
                }
                return Task::none();
            }
            Event::HideAccounts => {
                if let Some(popover) = &mut self.popover {
                    popover.expanded = false;
                    popover.switching = false;
                    popover.switch_row_pointed = false;
                    popover.switch_flyout_pointed = false;
                    self.switch_seq = self.switch_seq.wrapping_add(1);
                }
                return Task::none();
            }
            Event::SwitchTo(id) => {
                self.popover = None;
                cx.dispatch(Action::SwitchDiscordAccount(id));
            }
            Event::Manage => {
                self.popover = None;
                cx.dispatch(Action::OpenManageAccounts);
            }
            Event::Choose(status) => {
                self.popover = None;
                cx.dispatch(Action::SetStatus(status));
            }
            Event::ChooseFor(status, minutes) => {
                self.popover = None;
                let ends = yapfast_core::clock::now_ms() + u64::from(minutes) * 60_000;
                cx.dispatch(Action::SetStatusUntil(status, ends));
            }
            Event::Times(status) => {
                if let Some(popover) = &mut self.popover {
                    popover.timed = status;
                }
                return Task::none();
            }
            // As Discord's client does, back to Online, unless it was changed
            // meanwhile.
            Event::Ends(at) => {
                let state = cx.state();
                if state.discord_status_ends != Some(at)
                    || state.discord_presence == Some(AccountPresence::Online)
                {
                    return Task::none();
                }
                cx.dispatch(Action::SetStatus(AccountPresence::Online));
            }
            Event::FullProfile => {
                self.popover = None;
                if let Some(user) = cx.state().discord_user.clone() {
                    cx.dispatch(Action::ShowProfile { user, large: true });
                }
            }
            Event::EditProfile => {
                self.popover = None;
                cx.dispatch(Action::EditProfile);
            }
            Event::CustomStatus => {
                self.popover = None;
                cx.dispatch(Action::OpenStatusEditor);
            }
            Event::CopyId => {
                self.popover = None;
                let id = cx.state().discord_user.clone().unwrap_or_default();
                return iced::clipboard::write(id);
            }
            // The root opens Settings.
            Event::Settings => self.popover = None,
            Event::Text(text) => {
                if let Some(draft) = &mut self.draft {
                    draft.text = text;
                }
                return Task::none();
            }
            // The root opens the picker beside it.
            Event::Emoji => {}
            Event::RemoveEmoji => {
                if let Some(draft) = &mut self.draft {
                    draft.emoji = None;
                }
                return Task::none();
            }
            Event::ClearAfter(index) => {
                if let Some(draft) = &mut self.draft {
                    draft.clear = index;
                }
                return Task::none();
            }
            Event::Save => {
                let Some(draft) = self.draft.clone() else {
                    return Task::none();
                };
                cx.dispatch(Action::SetCustomStatus {
                    emoji: draft.emoji,
                    text: draft.text,
                    clear_after: match draft.clear {
                        1 => ClearAfter::Minutes(30),
                        2 => ClearAfter::Minutes(60),
                        3 => ClearAfter::Minutes(240),
                        4 => ClearAfter::Today,
                        _ => ClearAfter::Never,
                    },
                });
            }
            Event::Clear => cx.dispatch(Action::ClearCustomStatus),
            Event::Cancel => {
                cx.dispatch(Action::CloseStatusEditor);
                cx.request(Request::Focus(Focus::Default));
            }
        }
        cx.touch();
        Task::none()
    }

    /// Takes in the core's dialog: opening it starts from the status there
    /// is, and its field takes the keys.
    pub fn sync(&mut self, state: &AppState) -> Task<Message> {
        if self.ends != state.discord_status_ends {
            self.ends = state.discord_status_ends;
            if let Some(at) = self.ends {
                let left = at.saturating_sub(yapfast_core::clock::now_ms());
                let left = std::time::Duration::from_millis(left);
                return Task::batch([
                    crate::after(left, message(Event::Ends(at))),
                    self.sync(state),
                ]);
            }
        }
        match (&state.status_editor, &self.draft) {
            (Some(_), None) => {
                let current = state.custom_status.as_ref();
                self.draft = Some(Draft {
                    text: current
                        .map(|status| status.text.clone())
                        .unwrap_or_default(),
                    emoji: current.and_then(|status| match (&status.emoji, &status.emoji_id) {
                        (Some(name), Some(id)) => Some(format!("{name}:{id}")),
                        (Some(emoji), None) => Some(emoji.clone()),
                        _ => None,
                    }),
                    clear: 0,
                });
                operation::focus(FIELD)
            }
            (None, Some(_)) => {
                self.draft = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// The emoji the picker gave, for the status.
    pub fn emoji(&mut self, key: String) {
        if let Some(draft) = &mut self.draft {
            draft.emoji = Some(key);
        }
    }
}

/// The popover over the account card, its foot 4 px above it.
pub fn popover_view<'a>(status: &'a Status, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View { s: status, cx }.popover()
}

impl<'a> View<'a> {
    fn popover(self) -> Option<Element<'a, Message>> {
        let popover = self.s.popover.as_ref()?;
        let theme = self.cx.look.theme;
        let state = self.cx.state;
        let (_, shown) = self.cx.profiles.account.as_ref()?;
        let inks = crate::profile::inks(self.cx, &shown.look, crate::profile::Mode::Account);
        // Discord's `UserProfileAccountPopout`: Edit Profile and the status
        // in one block, the accounts and the id in another, each row 32 px
        // with a line between them; the status's and the accounts' choices
        // open beside theirs as they're pointed at.
        let signed_in = state.discord_user.is_some();
        let status = state.discord_presence.unwrap_or_default();
        let accounts = !state.discord_accounts.is_empty();
        let mut first: Vec<Element<'a, Message>> = Vec::new();
        let mut second: Vec<Element<'a, Message>> = Vec::new();
        if signed_in {
            first.push(self.row(&inks, Icon::Pencil, tr("Edit Profile"), Event::EditProfile));
            first.push(self.status_row(&inks, status, popover.expanded));
            // One's badges are on the full profile.
            first.push(self.row(&inks, Icon::Ribbon, tr("Badges"), Event::FullProfile));
            if accounts {
                second.push(self.switch_row(&inks, popover.switching));
            }
            if self.cx.layout.developer_mode || !accounts {
                second.push(self.row(&inks, Icon::IdCard, tr("Copy User ID"), Event::CopyId));
            }
        } else {
            first.push(self.row(&inks, Icon::Settings, tr("User Settings"), Event::Settings));
        }
        let ends = state.discord_status_ends.filter(|_| signed_in);
        let (rows_first, rows_second) = (first.len() as f32, second.len() as f32);
        let block = |rows: f32| 16.0 + rows * MENU_ROW + (rows - 1.0).max(0.0) * MENU_GAP;
        let mut menus = column![menu_block(&inks, first)].spacing(12);
        if rows_second > 0.0 {
            menus = menus.push(menu_block(&inks, second));
        }
        let bottom =
            self.cx.look.window.height - crate::account::HEIGHT - crate::account::INSET - 5.0;
        let room = (bottom - 8.0).max(1.0);
        let (card, width, rim) = crate::profile::account_card(self.cx, shown, menus.into());
        let card = container(crate::widgets::scroll_view(card).height(Length::Shrink))
            .width(width)
            .max_height(room)
            .into();
        let card = crate::profile::account_popover(self.cx, Some(shown), width, card);
        let card = mouse_area(card)
            .on_enter(Message::Profile(crate::profile::Event::AccountPointed(
                true,
            )))
            .on_exit(Message::Profile(crate::profile::Event::AccountPointed(
                false,
            )));
        // Its line stands a pixel outside it, level with the account card.
        let left = crate::account::INSET - 1.0;
        let place = Place::new(
            crate::widgets::motion::grow(opaque(card)),
            Point::new(left, bottom),
            left,
        )
        .anchor(Anchor::Bottom);
        // How far over the card's foot each block's rows stand, from which
        // their choices' tops line up with them.
        let foot = bottom - rim - 20.0;
        let second_top = foot - block(rows_second);
        let note = if ends.is_some() { 16.0 } else { 0.0 };
        let first_foot = if rows_second > 0.0 {
            second_top - 12.0
        } else {
            foot
        };
        let first_top = first_foot - block(rows_first) - note;
        let beside = if popover.switching && accounts {
            Some((self.flyout(), second_top + 8.0))
        } else if popover.expanded && signed_in {
            Some((
                self.status_flyout(popover.timed),
                first_top + 8.0 + MENU_ROW + MENU_GAP,
            ))
        } else {
            None
        };
        let Some((flyout, top)) = beside else {
            return Some(place.into());
        };
        let place: Element<'a, Message> = place.into();
        // 12 px past the card, the strip between bridging back over it.
        let across = left + width - 24.0;
        let mut layers = stack![place, Place::new(flyout, Point::new(across, top), 8.0)];
        if let Some(at) = popover.timed.filter(|_| popover.expanded)
            && let Some(index) = STATUSES.iter().position(|(key, ..)| *key == at)
        {
            // Level with its own row, wherever the menu had to move to fit.
            let height = 18.0 + menu_top(STATUSES.len());
            let menu = top.min(self.cx.look.window.height - height - 8.0);
            layers = layers.push(Place::new(
                self.times(at),
                Point::new(across + FLYOUT_STATUS, menu + menu_top(index)),
                8.0,
            ));
        }
        Some(layers.into())
    }

    /// A row of the popover's: its icon, its words, lit under the pointer.
    fn row(
        self,
        inks: &crate::profile::look::Inks,
        icon: Icon,
        label: &'a str,
        pressed: Event,
    ) -> Element<'a, Message> {
        let face = self.cx.look.glyph(icon, 16, inks.link);
        mouse_area(menu_row(inks, face.into(), label, None, None, false, pressed))
            .on_enter(message(Event::HideAccounts))
            .into()
    }

    /// Switch Accounts, lit while its list is open, with the chevron of a
    /// submenu. The pointer on it opens the list; pressing it opens Manage
    /// Accounts, as Discord's client does.
    fn switch_row(self, inks: &crate::profile::look::Inks, open: bool) -> Element<'a, Message> {
        let face = self.cx.look.glyph(Icon::UserCircle, 16, inks.link);
        let chevron = self.cx.look.glyph(Icon::ChevronRight, 16, inks.link);
        mouse_area(menu_row(
            inks,
            face.into(),
            tr("Switch Accounts"),
            None,
            Some(chevron.into()),
            open,
            Event::Manage,
        ))
        .on_enter(message(Event::Accounts))
        .on_exit(message(Event::AccountsRowExit))
        .into()
    }

    /// The status as it is, whose choices open beside it, and until when if
    /// it ends by itself.
    fn status_row(
        self,
        inks: &crate::profile::look::Inks,
        status: AccountPresence,
        open: bool,
    ) -> Element<'a, Message> {
        let chevron = self.cx.look.glyph(Icon::ChevronRight, 16, inks.link);
        let ends = self.cx.state.discord_status_ends.map(|ends| {
            let now = yapfast_core::clock::now_ms() / 1000;
            let twelve_hour = self.cx.layout.prefs.twelve_hour();
            let at = yapfast_core::clock::sent(ends / 1000, now, twelve_hour, false);
            i18n::fill(tr("Until {}"), &[&at])
        });
        mouse_area(menu_row(
            inks,
            self.dot(status, 12.0),
            tr(presence_label(status)),
            ends,
            Some(chevron.into()),
            open,
            Event::Expand,
        ))
        .on_enter(message(Event::Expand))
        .on_exit(message(Event::AccountsRowExit))
        .into()
    }

    /// A status's dot, `side` across, see-through where it's cut.
    fn dot(self, status: AccountPresence, side: f32) -> Element<'a, Message> {
        match self.cx.mark(Mark::Status(status.indicator(), side as u32)) {
            Some(dot) => Pic::square(dot, side).into(),
            None => Space::new().width(side).height(side).into(),
        }
    }

    /// The statuses to choose, on Discord's menu: Online, a line, then the
    /// rest, each with what it means under it and how long it may last
    /// beside it.
    fn status_flyout(self, timed: Option<AccountPresence>) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let mut list = column![];
        for (index, (key, name, note)) in STATUSES.into_iter().enumerate() {
            if index == 1 {
                list = list.push(controls::menu_separator(theme));
            }
            let mut words = column![
                text(tr(name))
                    .size(14)
                    .line_height(iced::Pixels(18.0))
                    .font(crate::fonts::MEDIUM)
            ]
            .width(Length::Fill);
            if !note.is_empty() {
                words = words.push(
                    text(tr(note))
                        .size(12)
                        .line_height(iced::Pixels(16.0))
                        .color(theme.muted),
                );
            }
            let times = key != AccountPresence::Online;
            let line = row![
                container(self.dot(key, 10.0)).center_x(20).center_y(18),
                words
            ]
            .push(times.then(|| {
                container(self.cx.look.glyph(Icon::ChevronRight, 16, theme.text)).center_y(18)
            }))
            .spacing(8);
            list = list.push(
                mouse_area(choice(
                    theme,
                    line.into(),
                    timed == Some(key),
                    Event::Choose(key),
                ))
                .on_enter(message(Event::Times(times.then_some(key)))),
            );
        }
        self.beside(container(list).padding(9).width(FLYOUT_STATUS))
    }

    /// How long `status` may last, beside its row.
    fn times(self, status: AccountPresence) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let mut list = column![];
        for (label, minutes) in TIMES {
            let line = text(tr(label))
                .size(14)
                .line_height(iced::Pixels(18.0))
                .font(crate::fonts::MEDIUM)
                .width(Length::Fill);
            let event = match minutes {
                0 => Event::Choose(status),
                minutes => Event::ChooseFor(status, minutes),
            };
            list = list.push(choice(theme, line.into(), false, event));
        }
        self.beside(container(list).padding(9).width(FLYOUT))
    }

    /// A menu that opens beside its row: it, on the menus' ground, 12 px
    /// past the card's edge, the bare strip between them its own, so the
    /// pointer can cross it at any speed.
    fn beside(self, menu: container::Container<'a, Message>) -> Element<'a, Message> {
        let menu = menu.style(controls::menu_panel(self.cx.look.theme));
        mouse_area(container(opaque(menu)).padding(Padding::ZERO.left(36)))
            .on_enter(message(Event::AccountsFlyout(true)))
            .on_exit(message(Event::AccountsFlyout(false)))
            .into()
    }

    /// Switch Accounts' list: the accounts linked here, the one in use
    /// ticked, and Manage Accounts under them. The bare strip between the
    /// row's end and the list counts as the list, so the pointer can cross
    /// it at any speed.
    fn flyout(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let state = self.cx.state;
        let active = theme.grey(0x1f, 0x1f);
        let mut list = column![];
        for account in &state.discord_accounts {
            list = list.push(self.account_choice(account, account.id == state.discord_active));
        }
        list = list.push(controls::menu_separator(theme)).push(
            button(
                container(
                    text(tr("Manage Accounts"))
                        .size(14)
                        .font(crate::fonts::MEDIUM)
                        .color(theme.text)
                        .wrapping(text::Wrapping::None),
                )
                .height(Length::Fill)
                .align_y(Alignment::Center),
            )
            .padding([0, 8])
            .height(controls::ITEM)
            .width(Length::Fill)
            .on_press(message(Event::Manage))
            .style(controls::lit_style(None, active, 4.0)),
        );
        self.beside(container(list).padding(9).width(FLYOUT))
    }

    /// One account in the list: its picture, its username and, on the one
    /// in use, the accent's tick.
    fn account_choice(self, account: &'a DiscordAccount, in_use: bool) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let mut line = row![
            self.cx
                .avatar(account.avatar.as_deref(), account.label(), 24.0, 12.0, 1.0),
            self.cx.cover_any(
                &[
                    crate::privacy::Detail::Usernames,
                    crate::privacy::Detail::Account
                ],
                crate::elide::elide(account.label())
                    .size(14)
                    .color(theme.text)
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if account.needs_login {
            line = line.push(text(tr("Link again")).size(12).color(theme.secondary));
        } else if in_use {
            line = line.push(active_tick(self.cx));
        }
        let active = theme.active;
        button(
            container(line)
                .height(Length::Fill)
                .align_y(Alignment::Center),
        )
        .padding([0, 8])
        .height(ROW)
        .width(Length::Fill)
        .on_press(message(if account.needs_login {
            Event::Manage
        } else {
            Event::SwitchTo(account.id.clone())
        }))
        .style(controls::lit_style(None, active, 4.0))
        .into()
    }
}

/// The custom status's dialog.
pub fn dialog_view<'a>(status: &'a Status, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View { s: status, cx }.view()
}

/// The dialog's draft and what it reads, as its parts draw them.
#[derive(Clone, Copy)]
struct View<'a> {
    s: &'a Status,
    cx: Ctx<'a>,
}

impl<'a> View<'a> {
    fn view(self) -> Option<Element<'a, Message>> {
        let editor = self.cx.state.status_editor.as_ref()?;
        let draft = self.s.draft.as_ref()?;
        let theme = self.cx.look.theme;
        let head = self
            .cx
            .look
            .dialog_head(tr("Set a custom status"), message(Event::Cancel));
        let emoji = crate::dialogs::emoji_slot(
            self.cx,
            draft.emoji.as_deref(),
            message(Event::Emoji),
            message(Event::RemoveEmoji),
        );
        let field = form::field(theme, FIELD, tr("What's happening?"), &draft.text)
            .padding(10)
            .on_input(|text| message(Event::Text(text)))
            .on_submit(message(Event::Save));
        let mut body = column![
            head,
            row![emoji, field].spacing(8).align_y(Alignment::Center),
            text(tr("CLEAR AFTER"))
                .size(12)
                .font(BOLD)
                .color(theme.muted),
            controls::choices(theme, &CLEAR.map(tr), draft.clear, |index| message(
                Event::ClearAfter(index)
            )),
        ]
        .spacing(12)
        .padding(20);
        if let Some(error) = &editor.error {
            body = body.push(form::error(theme, error.as_str()));
        }
        let mut foot = row![].spacing(8).align_y(Alignment::Center);
        if self.cx.state.custom_status.is_some() {
            foot = foot.push(action(
                theme,
                tr("Clear status"),
                Kind::Ghost,
                (!editor.saving).then(|| message(Event::Clear)),
            ));
        }
        foot = foot
            .push(Space::new().width(Length::Fill))
            .push(action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                Some(message(Event::Cancel)),
            ))
            .push(action(
                theme,
                if editor.saving {
                    tr("Saving...")
                } else {
                    tr("Save")
                },
                Kind::Primary,
                (!editor.saving).then(|| message(Event::Save)),
            ));
        body = body.push(container(foot).padding(Padding {
            top: 4.0,
            ..Padding::ZERO
        }));
        let width = DIALOG.min(self.cx.look.window.width - 48.0);
        Some(dialog(theme, body.into(), width, message(Event::Cancel)))
    }
}

/// The accent's disc with a tick in it, which marks the account in use.
fn active_tick<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let accent = theme.accent;
    cx.look
        .glyph(Icon::Check, 10, theme.on_accent)
        .boxed(16)
        .style(move |_| rounded(accent, 8))
        .into()
}

/// One of the popover's blocks: its rows on a tile, a line between them.
fn menu_block<'a>(
    inks: &crate::profile::look::Inks,
    rows: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let (tile, edge, line) = (inks.tile, inks.tile_edge, inks.edge);
    let mut list = column![];
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            list = list.push(
                container(controls::bar(line, Length::Fill, 1))
                    .padding([(MENU_GAP as u16 - 1) / 2, 4]),
            );
        }
        list = list.push(row);
    }
    container(list)
        .padding(8)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(tile.into()),
            border: crate::style::edge(edge, 8.0),
            ..Default::default()
        })
        .into()
}

/// How far down the statuses' menu row `index` starts, past its padding.
fn menu_top(index: usize) -> f32 {
    let rows = STATUSES.iter().take(index).enumerate();
    rows.map(|(at, (.., note))| {
        let line = if at == 0 { 17.0 } else { 0.0 };
        line + if note.is_empty() { 34.0 } else { 50.0 }
    })
    .sum()
}

/// A choice in a menu beside the popover, lit under the pointer or while
/// what it opens is.
fn choice<'a>(
    theme: &crate::theme::Theme,
    line: Element<'a, Message>,
    open: bool,
    pressed: Event,
) -> Element<'a, Message> {
    let (rest, lit, ground) = (theme.text, theme.strong(), theme.grey(0x1f, 0x1f));
    button(line)
        .padding(8)
        .width(Length::Fill)
        .on_press(message(pressed))
        .style(move |_, status| {
            let on = open || controls::lights(status);
            button::Style {
                background: on.then(|| ground.into()),
                text_color: if on { lit } else { rest },
                border: crate::style::round(4),
                ..Default::default()
            }
        })
        .into()
}

/// A row of a block: 32 px, its 16 px icon, its words 14 px medium, and what
/// ends it.
fn menu_row<'a>(
    inks: &crate::profile::look::Inks,
    face: Element<'a, Message>,
    label: &'a str,
    note: Option<String>,
    end: Option<Element<'a, Message>>,
    open: bool,
    pressed: Event,
) -> Element<'a, Message> {
    let (rest, lit, ground) = (inks.link, inks.strong, inks.tile_hover);
    let words = text(label)
        .size(14)
        .line_height(iced::Pixels(16.0))
        .font(crate::fonts::MEDIUM)
        .wrapping(text::Wrapping::None);
    let height = MENU_ROW + if note.is_some() { 16.0 } else { 0.0 };
    let words = column![words]
        .push(note.map(|note| {
            text(note)
                .size(12)
                .line_height(iced::Pixels(16.0))
                .font(crate::fonts::MEDIUM)
        }))
        .width(Length::Fill);
    button(
        row![container(face).center(16), words]
            .push(end)
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .padding(8)
    .height(height)
    .width(Length::Fill)
    .on_press(message(pressed))
    .style(move |_, status| {
        let on = open || controls::lights(status);
        button::Style {
            background: on.then(|| ground.into()),
            text_color: if on { lit } else { rest },
            border: crate::style::round(8),
            ..Default::default()
        }
    })
    .into()
}
