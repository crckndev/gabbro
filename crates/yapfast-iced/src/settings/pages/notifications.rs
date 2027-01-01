//! Notifications: desktop notifications, what they show, and on Windows
//! the taskbar's flash.

use iced::Element;

use super::{Pref, pref};
use crate::settings::{Card, Key, Page};
use crate::{app::Message, controls, form};
use yapfast_core::i18n::{self, later, tr};

impl<'a> Page<'a> {
    /// The page as Discord's client has it: what notifies, the sounds that
    /// do, and the badge.
    fn plain_notifications(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let prefs = &self.cx.layout.prefs;
        let on = prefs.notifications.unwrap_or(true);
        let words = prefs.notification_text.unwrap_or(true);
        let flash = prefs.flash_taskbar.unwrap_or(true);
        let mut overview = form::section(tr("Overview"))
            .push(
                self.says(
                    Key::Notifications,
                    later("Enable Desktop Notifications"),
                    later("If you're looking for per-channel or per-server notifications, right-click the desired server icon and select Notification Settings."),
                )
                .switch(theme, on, Some(pref(Pref::Notifications(!on))))
                .view(look),
            )
            .push(
                self.switch(
                    Key::NotificationText,
                    words,
                    on.then(|| pref(Pref::NotificationText(!words))),
                )
                .off((!on).then_some(tr("Desktop notifications are off.")))
                .view(look),
            );
        // What Windows said of the last one, where it holds them back.
        let blocked = crate::desktop::desktop().notifications_blocked();
        overview = overview.push(
            form::setting(tr("Test Notification"))
                .hint(match blocked {
                    Some(why) => i18n::fill(
                        tr("{} Turn them on in Windows Settings, under System, Notifications."),
                        &[&tr(why)],
                    ),
                    None => tr("Sends one now. If nothing shows up, check Do Not Disturb in Windows Settings.").to_owned(),
                })
                .end(controls::action(
                    theme,
                    tr("Send"),
                    controls::Kind::Plain,
                    on.then_some(Message::Shell(crate::shell::Event::TestNotification)),
                ))
                .view(look),
        );
        if cfg!(windows) {
            overview = overview.push(
                self.says(
                    Key::FlashTaskbar,
                    later("Enable Taskbar Flashing"),
                    later("Flashes the app in your taskbar when you have new notifications."),
                )
                .switch(theme, flash, Some(pref(Pref::FlashTaskbar(!flash))))
                .view(look),
            );
        }
        let voice = &self.cx.layout.voice;
        let silent = voice.sound_volume == Some(0);
        let sounds = form::section(tr("Sounds"))
            .push(self.sound_list(&[
                (10, later("New Message")),
                (11, later("New Message in the channel I’m currently reading")),
                (12, later("Mention")),
            ]))
            .push(
                form::setting(tr("Disable All Notification Sounds"))
                    .hint(tr("Disables all notification sounds, including voice & video sound effects. Your individual sound preferences will be saved and restored if you turn this off."))
                    .switch(
                        theme,
                        silent,
                        Some(pref(Pref::SoundVolume(if silent { 100 } else { 0 }, true))),
                    )
                    .view(look),
            )
            .push(self.related(&[(
                crate::settings::Section::Voice,
                later("Enable/disable sounds that play when you’re in a call, like Mute, Unmute, Deafen, and more."),
            )]));
        form::sections(
            overview
                .view(look)
                .into_iter()
                .chain(sounds.view(look)),
        )
    }

    pub(in crate::settings) fn notifications_page(self) -> Element<'a, Message> {
        if self.cx.look.theme.bonfire {
            return self.plain_notifications();
        }
        let look = self.cx.look;
        let prefs = &self.cx.layout.prefs;
        let on = prefs.notifications.unwrap_or(true);
        let rules = if cfg!(feature = "matrix") && self.linked() {
            tr(
                "Each Discord server's notification settings and your Matrix notification rules decide",
            )
        } else if cfg!(feature = "matrix") {
            tr("Your Matrix notification rules decide")
        } else {
            tr("Each Discord server's notification settings decide")
        };
        let words = prefs.notification_text.unwrap_or(true);
        let more = crate::app::settings(crate::settings::Event::More(Key::Notifications));
        let mut card = self
            .card(Card::Notifications)
            .push(
                self.row(Key::Notifications)
                    .more(
                        i18n::fill(
                            tr("{} which messages notify: usually DMs and mentions."),
                            &[&rules],
                        ),
                        self.s.more == Some(Key::Notifications),
                        more,
                    )
                    .switch(look.theme, on, Some(pref(Pref::Notifications(!on))))
                    .view(look),
            )
            .push(
                self.switch(
                    Key::NotificationText,
                    words,
                    on.then(|| pref(Pref::NotificationText(!words))),
                )
                .off((!on).then_some(tr("Desktop notifications are off.")))
                .view(look),
            );
        // Only on Windows, as Discord's client offers it: on Linux an
        // attention request can bring the window forward or switch the
        // desktop to it, which a message mustn't.
        if cfg!(windows) {
            card = card.push(self.flip(
                Key::FlashTaskbar,
                prefs.flash_taskbar.unwrap_or(true),
                Pref::FlashTaskbar,
            ));
        }
        form::sections(card.view(look))
    }
}
