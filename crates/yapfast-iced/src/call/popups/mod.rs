//! What opens from the call's controls, above the control: the device menus
//! (with the microphone's level and noise suppression), the soundboard, and
//! someone's voice menu with its volume controls; and the share popup, over
//! the window.

use std::borrow::Cow;
use yapfast_core::i18n::tr;

use iced::{
    Element, Point, Task,
    widget::{column, container, opaque, operation},
};
use yapfast_core::{meter::InputMeter, voice::Command};

use super::Popup;
use crate::{
    app::{App, Message, NOBODY},
    controls::{Check, Item, Light, menu_panel},
    pictures::Icon,
    widgets::{Anchor, Place},
};

pub mod device;
pub mod person;
pub mod share;
pub mod soundboard;
use device::DEVICE_WIDTH;
pub use device::device_rows;
pub use share::{Share, ShareEvent};
pub(crate) use soundboard::SOUNDBOARD_WIDTH;

pub(super) fn open_popup(app: &mut App, popup: Popup) -> Task<Message> {
    // A second click closes it.
    if app.call.popup == Some(popup) {
        close_popup(app);
        return Task::none();
    }
    close_popup(app);
    match popup {
        Popup::Input | Popup::Output | Popup::Camera => {
            app.client
                .dispatch(yapfast_core::application::Action::Voice(Command::Devices));
            if popup == Popup::Input {
                let microphone = app.client.state().voice.microphone.clone();
                app.call.meter = Some(InputMeter::start(microphone.as_deref()));
            }
            app.call.popup = Some(popup);
        }
        Popup::SoundboardVolume | Popup::MoreOptions => app.call.popup = Some(popup),
        Popup::Soundboard => {
            let pictures: Vec<String> = app
                .client
                .state()
                .voice
                .soundboard
                .iter()
                .flat_map(|groups| groups.iter())
                .flat_map(|group| &group.sounds)
                .filter_map(|sound| sound.picture.clone())
                .collect();
            if !pictures.is_empty() {
                app.client
                    .dispatch(yapfast_core::application::Action::LoadPictures(pictures));
            }
            app.call.popup = Some(popup);
        }
        Popup::Share => return share::open(app),
        Popup::Link => {
            app.call.popup = Some(popup);
            crate::call::details::read_link(app);
            return Task::none();
        }
    }
    Task::batch([app.sync(), operation::focus(NOBODY)])
}

pub fn close_popup(app: &mut App) {
    let link = app.call.popup == Some(Popup::Link);
    app.call.popup = None;
    app.call.region_picker = None;
    if link {
        app.call.details.tab = super::LinkTab::Connection;
        crate::call::details::read_link(app);
    }
    app.call.share = None;
    app.call.listing = false;
    app.call.soundboard_volume = None;
    app.call.meter = None;
}

/// The popup open from a control, above it; the share popup over the window.
pub fn call_popup_view<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let popup = ctx.call.popup?;
    let (panel, width) = match popup {
        Popup::Input => (
            crate::call::popups::device::device_menu(ctx, true),
            DEVICE_WIDTH,
        ),
        Popup::Output => (
            crate::call::popups::device::device_menu(ctx, false),
            DEVICE_WIDTH,
        ),
        Popup::Camera => (crate::call::popups::device::camera_menu(ctx), DEVICE_WIDTH),
        Popup::Share => return Some(share::popup(ctx, ctx.call.share.as_ref()?)),
        Popup::MoreOptions => (more_options(ctx)?, 250.0),
        Popup::SoundboardVolume => (
            container(device::call_soundboard_slider(ctx))
                .padding([10, 14])
                .into(),
            DEVICE_WIDTH,
        ),
        Popup::Soundboard => (
            crate::call::popups::soundboard::soundboard(ctx),
            SOUNDBOARD_WIDTH,
        ),
        // Under its signal, or above it without room.
        Popup::Link => {
            let spot = ctx.call.spot.get();
            return Some(
                Place::new(
                    crate::widgets::motion::grow(opaque(crate::call::details::link_card(ctx))),
                    spot.position(),
                    8.0,
                )
                .anchor(Anchor::Span(spot.height))
                .into(),
            );
        }
    };
    let spot = ctx.call.spot.get();
    let at = Point::new(spot.x - 6.0, spot.y - 6.0);
    let panel = crate::widgets::motion::grow(opaque(popup_panel(ctx, panel, width)));
    Some(Place::new(panel, at, 8.0).anchor(Anchor::Bottom).into())
}

/// A popup's panel, `width` wide.
fn popup_panel<'a>(
    ctx: crate::ctx::Ctx<'a>,
    content: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    let panel = container(content)
        .width(width)
        .style(menu_panel(ctx.look.theme));
    crate::controls::themed_outline(
        panel,
        ctx.look.theme,
        "menu",
        ctx.look.theme.menu_line,
        1.0,
        8.0,
    )
}

/// A row of a popup, lit under the pointer.
fn popup_row<'a>(
    ctx: crate::ctx::Ctx<'a>,
    label: impl Into<Cow<'a, str>>,
    subtitle: Option<Cow<'a, str>>,
    icon: Option<Icon>,
    check: Check,
    press: Option<Message>,
) -> Element<'a, Message> {
    let item = Item {
        label: label.into(),
        icon,
        danger: false,
        slot: false,
        disabled: press.is_none(),
        subtitle,
        check,
    };
    ctx.look
        .menu_item(item, Light::Pointer, press.unwrap_or(Message::Nothing))
}

fn more_options(ctx: crate::ctx::Ctx<'_>) -> Option<Element<'_, Message>> {
    use super::Event;
    use yapfast_core::application::MenuChoice;

    let call = ctx.state.voice.room.as_deref()?;
    let toggle = |label, checked, event| {
        popup_row(
            ctx,
            label,
            None,
            None,
            Check::Box(checked),
            Some(Message::Call(event)),
        )
    };
    let mut rows = column![].padding(crate::menus::PAD);
    if ctx.app.menu_choices(call).contains(&MenuChoice::Invite) {
        rows = rows.push(popup_row(
            ctx,
            tr("Invite to Voice"),
            None,
            Some(Icon::GroupPlus),
            Check::None,
            Some(Message::Call(Event::InviteToVoice)),
        ));
        rows = rows.push(crate::controls::separator(ctx.look.theme));
    }
    rows = rows
        .push(toggle(
            tr("Grid View"),
            ctx.call.focus.is_none(),
            Event::Focus(ctx.call.focus.is_none().then_some(0)),
        ))
        .push(toggle(
            tr("Show My Own Camera"),
            !ctx.call.hide_own_camera,
            Event::ToggleOwnCamera,
        ))
        .push(toggle(
            tr("Show Non-Video Participants"),
            !ctx.call.hide_non_video,
            Event::ToggleNonVideo,
        ))
        .push(crate::controls::separator(ctx.look.theme))
        .push(popup_row(
            ctx,
            tr("Voice & Video Settings"),
            None,
            Some(Icon::Settings),
            Check::None,
            Some(crate::app::settings(crate::settings::Event::Open(
                crate::settings::Section::Voice,
            ))),
        ));
    if let Some(room) = super::details::region_room(ctx) {
        rows = rows.push(container(super::details::region_picker(ctx, room)).padding([4, 8]));
    }
    Some(rows.into())
}
