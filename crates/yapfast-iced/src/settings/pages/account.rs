//! My Account: this account's card with its profile and status, reconnect
//! and sign out; and what the account's buttons do, the blocked list's
//! Show more among them.

use iced::{
    Alignment, Element, Length,
    widget::{Space, column, row, text},
};
use yapfast_core::{
    application::Action,
    chat::RelationshipChange,
    i18n::{later, tr},
};

use super::{AccountEvent, UsernameDraft, account_message};
use crate::settings::{Event, Page, Settings};
use crate::{
    app::Message,
    controls::{Kind, action, field},
    ctx::{Cx, Request, Screen},
    fonts::{BOLD, MEDIUM},
    form::{self},
    people::StatusInk,
    pictures::Icon,
};

/// The local name's field.
const LOCAL_NAME_FIELD: &str = "account-local-name";
/// The new username's field in the "Change your username" dialog, which
/// takes the keys as the dialog opens.
pub(in crate::settings) const USERNAME_FIELD: &str = "account-username";

/// The Discord account's blocked list shows five more at a time.
pub(in crate::settings) const BLOCKED_STEP: usize = 5;

impl Settings {
    /// The username dialog closes once Discord took the name it sent.
    pub fn account_sync(&mut self, cx: &mut Cx<'_>) {
        if let Some(draft) = &self.username_draft
            && draft.submitted
            && !cx.state().username_saving
            && cx.state().username_error.is_none()
        {
            self.username_draft = None;
            cx.touch();
        }
    }

    pub(in crate::settings) fn account_event(&mut self, event: AccountEvent, cx: &mut Cx<'_>) {
        let action = match event {
            AccountEvent::Reconnect => Action::RetrySync,
            AccountEvent::CustomStatus => {
                cx.request(Request::Close(Screen::Settings));
                Action::OpenStatusEditor
            }
            AccountEvent::LocalName(on) => {
                cx.layout.local_name_on = on;
                cx.keep("local_name_on", on);
                Action::LocalName(cx.layout.shown_local_name())
            }
            AccountEvent::LocalNameInput(name) => {
                cx.keep("local_name", &name);
                cx.layout.local_name = name;
                Action::LocalName(cx.layout.shown_local_name())
            }
            AccountEvent::EditUsername => {
                let current = cx.state().account_username.clone().unwrap_or_default();
                self.username_draft = Some(UsernameDraft {
                    username: current,
                    password: String::new(),
                    submitted: false,
                });
                Action::ClearUsernameError
            }
            // It stays open while Discord answers, as Discord's does.
            AccountEvent::CancelUsername => {
                if cx.state().username_saving {
                    return;
                }
                self.username_draft = None;
                Action::ClearUsernameError
            }
            AccountEvent::UsernameInput(value) => {
                if let Some(draft) = &mut self.username_draft {
                    draft.username = value;
                    draft.submitted = false;
                }
                Action::ClearUsernameError
            }
            AccountEvent::PasswordInput(value) => {
                if let Some(draft) = &mut self.username_draft {
                    draft.password = value;
                    draft.submitted = false;
                }
                Action::ClearUsernameError
            }
            AccountEvent::SaveUsername => {
                let Some(draft) = &mut self.username_draft else {
                    return;
                };
                draft.submitted = true;
                Action::ChangeUsername {
                    username: draft.username.clone(),
                    password: draft.password.clone(),
                }
            }
            AccountEvent::SignOut => {
                cx.request(Request::Close(Screen::Settings));
                Action::Logout
            }
            AccountEvent::Unlink => Action::UnlinkDiscord,
            AccountEvent::Unblock(user) => Action::ChangeRelationship {
                user,
                change: RelationshipChange::Unblock,
                location: "ContextMenu",
            },
            AccountEvent::MoreBlocked => {
                self.blocked_shown += BLOCKED_STEP;
                return;
            }
            AccountEvent::Unignore(user) => Action::ChangeRelationship {
                user,
                change: RelationshipChange::Unignore,
                location: "ContextMenu",
            },
            AccountEvent::MoreIgnored => {
                self.ignored_shown += BLOCKED_STEP;
                return;
            }
            AccountEvent::Open(page) => {
                crate::browser::open(page);
                return;
            }
            AccountEvent::Reveal(email) => {
                let shown = if email {
                    &mut self.shown_email
                } else {
                    &mut self.shown_phone
                };
                *shown = !*shown;
                return;
            }
        };
        cx.dispatch(action);
    }
}

impl<'a> Page<'a> {
    /// Discord's "Change your username" dialog over Settings, while its
    /// Edit is open: the new username, the current password, and Done.
    pub(in crate::settings) fn username_dialog(self) -> Option<Element<'a, Message>> {
        let draft = self.s.username_draft.as_ref()?;
        let theme = self.cx.look.theme;
        let state = self.cx.state;
        let saving = state.username_saving;
        let save = (!saving && !draft.username.trim().is_empty() && !draft.password.is_empty())
            .then(|| account_message(AccountEvent::SaveUsername));
        let cancel = account_message(AccountEvent::CancelUsername);
        let mut username = field(theme, USERNAME_FIELD, "", &draft.username, false, !saving);
        let mut password = field(
            theme,
            "account-password",
            "",
            &draft.password,
            true,
            !saving,
        );
        if !saving {
            username = username
                .on_input(|value| account_message(AccountEvent::UsernameInput(value)))
                .on_submit_maybe(save.clone());
            password = password
                .on_input(|value| account_message(AccountEvent::PasswordInput(value)))
                .on_submit_maybe(save.clone());
        }
        let mut body = column![
            self.cx
                .look
                .dialog_head(tr("Change your username"), cancel.clone()),
            form::note(
                theme,
                tr("Enter a new username and your existing password.")
            ),
            column![
                form::heading(theme, tr("USERNAME")),
                self.cx.cover_any(
                    &[
                        crate::privacy::Detail::Usernames,
                        crate::privacy::Detail::Account
                    ],
                    username
                ),
                form::note(
                    theme,
                    tr("Please only use numbers, letters, underscores _ , or periods.")
                ),
            ]
            .spacing(8),
            column![form::heading(theme, tr("CURRENT PASSWORD")), password].spacing(8),
        ]
        .spacing(16)
        .padding(20);
        if let Some(error) = &state.username_error {
            body = body.push(form::error(theme, error.as_str()).width(Length::Fill));
        }
        body = body.push(
            row![
                Space::new().width(Length::Fill),
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Ghost,
                    (!saving).then(|| cancel.clone())
                ),
                action(
                    theme,
                    if saving { tr("Saving...") } else { tr("Done") },
                    Kind::Primary,
                    save
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        let width = (self.cx.look.window.width - 48.0).min(440.0);
        Some(crate::dialog::dialog(theme, body.into(), width, cancel))
    }

    /// The page as Discord's client has it: how it's reached, its password
    /// and security, its standing, Family Center, and closing it. What only
    /// Discord can change opens there.
    fn plain_account_page(self) -> Element<'a, Message> {
        const HERE: &str = "https://discord.com/settings/account";
        let look = self.cx.look;
        let theme = look.theme;
        let state = self.cx.state;
        let strong = theme.strong();
        let words = |words: std::borrow::Cow<'a, str>, ink| {
            text(words)
                .size(16)
                .line_height(iced::Pixels(20.0))
                .font(MEDIUM)
                .color(ink)
                .wrapping(text::Wrapping::None)
        };
        let covered = self.cx.privacy.covers(crate::privacy::Detail::Account);
        // A value and its button, 40 px tall.
        let valued = |label: &'static str,
                      value: Option<Element<'a, Message>>,
                      button: &'static str,
                      event: AccountEvent| {
            Element::from(
                row![words(label.into(), strong).width(Length::Fill)]
                    .push(value)
                    .push(
                        iced::widget::container(
                            action(theme, button, Kind::Plain, Some(account_message(event)))
                                .wide(40.0),
                        )
                        .width(100),
                    )
                    .spacing(16)
                    .height(40)
                    .align_y(Alignment::Center),
            )
        };
        // A row that leads somewhere, `end` before its chevron.
        let led = |face: Element<'a, Message>, end: Option<&'static str>, page: &'static str| {
            Element::from(
                iced::widget::button(
                    row![iced::widget::container(face).width(Length::Fill)]
                        .push(end.map(|end| words(end.into(), theme.text)))
                        .push(look.glyph(Icon::ChevronRight, 24, theme.text))
                        .spacing(12)
                        .align_y(Alignment::Center),
                )
                .padding(0)
                .width(Length::Fill)
                .on_press(account_message(AccountEvent::Open(page)))
                .style(|_, _| iced::widget::button::Style::default()),
            )
        };
        let hidden = || words(tr("Hidden by streamer mode").into(), theme.secondary).into();
        let masked = |whole: &str, shown: bool, email: bool| -> Element<'a, Message> {
            let value = if shown { whole.to_owned() } else { mask(whole) };
            row![
                words(value.into(), theme.text),
                iced::widget::button(words(
                    if shown { tr("Hide") } else { tr("Reveal") }.into(),
                    theme.ink(0x8a_9cfe, 0x63_74f4),
                ))
                .padding(0)
                .on_press(account_message(AccountEvent::Reveal(email)))
                .style(|_, _| iced::widget::button::Style::default()),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        };
        let email = match state.account_email.as_deref() {
            _ if covered => hidden(),
            Some(email) => masked(email, self.s.shown_email, true),
            None => words(tr("You haven't added an email yet.").into(), theme.text).into(),
        };
        let phone = match state.account_phone.as_deref() {
            _ if covered => hidden(),
            Some(phone) => masked(phone, self.s.shown_phone, false),
            None => words(tr("You haven't added a phone number yet.").into(), theme.text).into(),
        };
        let username = if covered || self.cx.privacy.covers(crate::privacy::Detail::Usernames) {
            hidden()
        } else {
            words(
                state.account_username.clone().unwrap_or_default().into(),
                theme.text,
            )
            .into()
        };
        let part = |title: &'static str, rows: Vec<Element<'a, Message>>| {
            column![
                iced::widget::container(
                    text(tr(title))
                        .size(24)
                        .line_height(iced::Pixels(32.0))
                        .font(MEDIUM)
                        .color(strong)
                )
                .id(form::section_id(tr(title)))
                .height(32),
                column(rows).spacing(32),
            ]
            .spacing(32)
            .width(Length::Fill)
            .into()
        };
        let note = |words: &'static str| {
            text(words)
                .size(14)
                .line_height(iced::Pixels(18.0))
                .color(theme.secondary)
        };
        let tile = {
            let ground = iced::Color {
                a: 0.08,
                ..crate::style::hex(0x99_9999)
            };
            iced::widget::container(look.glyph(Icon::CircleCheck, 24, theme.live))
                .center(48)
                .style(move |_| crate::style::rounded(ground, 8))
        };
        let ending = |name: &'static str, hint: &'static str, button: Element<'a, Message>| {
            Element::from(
                row![
                    column![words(name.into(), strong), note(hint)]
                        .spacing(4)
                        .width(Length::Fill),
                    button,
                ]
                .spacing(16)
                .align_y(Alignment::Center),
            )
        };
        // A name only this device shows, with no rules for it.
        let local_on = self.cx.layout.local_name_on;
        let mut local = column![
            row![
                column![
                    words(tr("Local Name").into(), strong),
                    note(tr(
                        "What you're called in this app, on this PC only. Nobody else sees it and Discord never gets it."
                    )),
                ]
                .spacing(4)
                .width(Length::Fill),
                form::toggle(
                    theme,
                    local_on,
                    Some(account_message(AccountEvent::LocalName(!local_on)))
                ),
            ]
            .spacing(16)
            .align_y(Alignment::Center)
        ]
        .spacing(12);
        if local_on {
            local = local.push(
                crate::controls::field(
                    theme,
                    LOCAL_NAME_FIELD,
                    tr("Anything: one letter, symbols, emoji"),
                    &self.cx.layout.local_name,
                    false,
                    true,
                )
                .on_input(|name| account_message(AccountEvent::LocalNameInput(name))),
            );
        }
        form::sections([
            part(
                later("Account Info"),
                vec![
                    valued(
                        tr("Username"),
                        Some(username),
                        tr("Edit"),
                        AccountEvent::EditUsername,
                    ),
                    local.into(),
                    valued(tr("Email"), Some(email), tr("Edit"), AccountEvent::Open(HERE)),
                    valued(
                        tr("Phone Number"),
                        Some(phone),
                        if state.account_phone.is_some() {
                            tr("Edit")
                        } else {
                            tr("Add")
                        },
                        AccountEvent::Open(HERE),
                    ),
                ],
            ),
            part(
                later("Password & Security"),
                vec![
                    valued(tr("Password"), None, tr("Edit"), AccountEvent::Open(HERE)),
                    led(
                        words(tr("Multi-Factor Authentication").into(), strong).into(),
                        Some(if state.account_mfa {
                            tr("Enabled")
                        } else {
                            tr("Set up")
                        }),
                        HERE,
                    ),
                    led(
                        words(tr("Logged-in Devices").into(), strong).into(),
                        None,
                        "https://discord.com/settings/sessions",
                    ),
                ],
            ),
            part(
                later("Account Standing"),
                vec![led(
                    row![
                        tile,
                        words(tr("Account Standing").into(), strong),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center)
                    .into(),
                    None,
                    "https://discord.com/settings/account-standing",
                )],
            ),
            part(
                later("Family Center"),
                vec![led(
                    column![
                        words(tr("Set up Family Center").into(), strong),
                        note(tr(
                            "Stay informed about your teen’s experience on Discord. See their activity, manage key safety settings, and start better conversations together."
                        )),
                    ]
                    .spacing(4)
                    .into(),
                    None,
                    "https://discord.com/settings/family-center",
                )],
            ),
            column![
                ending(
                    tr("Disable your account"),
                    tr("Temporarily disable your account."),
                    action(
                        theme,
                        tr("Disable Account"),
                        Kind::Plain,
                        Some(account_message(AccountEvent::Open(HERE))),
                    )
                    .ink(theme.danger_text)
                    .into(),
                ),
                ending(
                    tr("Close your account"),
                    tr("Permanently close your account."),
                    action(
                        theme,
                        tr("Delete Account"),
                        Kind::Danger,
                        Some(account_message(AccountEvent::Open(HERE))),
                    )
                    .into(),
                ),
            ]
            .spacing(32)
            .padding(iced::Padding::ZERO.top(13))
            .into(),
        ])
    }

    /// Two cards. Account: who's signed in, with Edit profile, the Discord
    /// username and the custom status. This device: where the login is
    /// kept, Reconnect while offline, and signing out.
    pub(in crate::settings) fn account_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        if theme.bonfire && self.linked() && !self.cx.state.preview {
            return self.plain_account_page();
        }
        let state = self.cx.state;
        let account = self.cx.account;
        let linked = self.linked();
        let ink = crate::theme::rgb(theme.text);
        let avatar = self.cx.face(
            crate::pictures::Face::new(account.avatar.as_deref(), &account.name, 64.0)
                .decoration(state.account_decoration.as_deref(), false),
        );
        let identity = row![
            account.viewable_avatar(avatar),
            column![
                self.cx.cover_name(
                    &account.name,
                    Some(&account.username),
                    text(account.name.as_str())
                        .size(20)
                        .font(BOLD)
                        .color(theme.text)
                        .wrapping(text::Wrapping::None)
                ),
                self.cx.cover(
                    crate::privacy::Detail::Statuses,
                    self.cx
                        .status_line(&account.status, StatusInk::under_name(theme, 1.0))
                )
            ]
            .spacing(2)
            .width(Length::Fill)
        ]
        .push(linked.then(|| {
            action(
                theme,
                tr("Edit profile"),
                Kind::Plain,
                Some(crate::app::settings(Event::EditProfile)),
            )
            .small()
            .icon(look.icon(Icon::UserPen, 16, ink))
        }))
        .spacing(16)
        .align_y(Alignment::Center);
        let mut card = form::section(tr("Account")).push(form::padded(
            self.cx.cover(crate::privacy::Detail::Account, identity),
        ));
        if linked && !state.preview {
            card = card.push(
                form::setting(tr("Username"))
                    .hint(
                        if self.cx.privacy.covers(crate::privacy::Detail::Usernames)
                            || self.cx.privacy.covers(crate::privacy::Detail::Account)
                        {
                            tr("Hidden by streamer mode")
                        } else {
                            state.account_username.as_deref().unwrap_or(tr("Not set"))
                        },
                    )
                    .end(
                        action(
                            theme,
                            tr("Edit"),
                            Kind::Plain,
                            Some(account_message(AccountEvent::EditUsername)),
                        )
                        .small(),
                    )
                    .view(look),
            );
        }
        if linked {
            card = card.push(
                form::setting(tr("Custom status"))
                    .hint(tr("The line and emoji under your name."))
                    .end(
                        action(
                            theme,
                            if state.custom_status.is_some() {
                                tr("Change custom status")
                            } else {
                                tr("Set a custom status")
                            },
                            Kind::Plain,
                            Some(account_message(AccountEvent::CustomStatus)),
                        )
                        .small()
                        .icon(look.icon(Icon::SmilePlus, 16, ink)),
                    )
                    .view(look),
            );
        }
        let device = self.device_section();
        form::sections(card.view(look).into_iter().chain(device.view(look)))
    }

    /// This device: where the login is kept, Reconnect while offline, and
    /// signing out.
    pub(in crate::settings) fn device_section(self) -> form::Section<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let state = self.cx.state;
        let ink = crate::theme::rgb(theme.text);
        let mut device = form::section(tr("This device"));
        if let Some(storage) = state.storage {
            device = device.push(
                form::setting(tr("Where your login is kept"))
                    .hint(tr(storage))
                    .view(look),
            );
        }
        if !state.preview && !state.online {
            device = device.push(
                form::setting(tr("Gabbro is offline"))
                    .hint(tr("Reconnect asks Discord to try again now."))
                    .end(
                        action(
                            theme,
                            tr("Reconnect"),
                            Kind::Plain,
                            (!state.busy).then_some(account_message(AccountEvent::Reconnect)),
                        )
                        .small()
                        .icon(look.icon(Icon::Refresh, 16, ink)),
                    )
                    .view(look),
            );
        }
        let leave = if state.preview {
            form::setting(tr("You're in the preview")).end(
                action(
                    theme,
                    tr("Back to sign in"),
                    Kind::Plain,
                    Some(account_message(AccountEvent::SignOut)),
                )
                .small()
                .icon(look.icon(Icon::LogOut, 16, ink)),
            )
        } else {
            form::setting(tr("Sign out of Gabbro"))
                .hint(tr("Leave this account on this device."))
                .end(
                    action(
                        theme,
                        tr("Sign out"),
                        Kind::Danger,
                        (!state.busy && state.sending.is_none())
                            .then_some(account_message(AccountEvent::SignOut)),
                    )
                    .small()
                    .icon(look.icon(
                        Icon::LogOut,
                        16,
                        crate::theme::rgb(theme.on_danger),
                    )),
                )
        };
        device.push(leave.view(look))
    }
}

/// An email address or a phone number with stars for all but its domain or
/// last four digits, as Discord masks them.
fn mask(whole: &str) -> String {
    match whole.split_once('@') {
        Some((name, domain)) => format!("{}@{domain}", "*".repeat(name.chars().count())),
        None => {
            let kept = whole.chars().count().saturating_sub(4);
            let last: String = whole.chars().skip(kept).collect();
            format!("{}{last}", "*".repeat(kept))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_address_and_a_number_are_masked() {
        assert_eq!(super::mask("alice@example.org"), "*****@example.org");
        assert_eq!(super::mask("+15551234567"), "********4567");
    }
}
