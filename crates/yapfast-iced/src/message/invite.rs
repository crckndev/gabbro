//! An invite in a message as Discord's client draws it: a server's card,
//! its banner tinted by its icon, with its counts, since when it is and a
//! green button; or, for an invite that's no good, a wide card that says so.
//! BetterInvites adds who sent it and when it ends.

use std::{cell::RefCell, collections::HashMap};

use iced::{
    Alignment, Color, Element, Length, Padding, Size,
    widget::{Space, column, container, row, stack, text},
};
use yapfast_core::{
    application::InlineInvite,
    chat::InvitePreview,
    emoji::card::grouped,
    i18n::{self, tr},
};

use crate::{
    app::Message,
    controls,
    ctx::Ctx,
    fonts::{MEDIUM, REGULAR, SEMIBOLD},
    pictures::Icon,
    widgets::Pic,
};

/// The server's card's width and its banner's height, inside its line.
const WIDTH: f32 = 302.0;
const BANNER: Size = Size::new(300.0, 72.0);
/// The icon, and the ground round it which reaches over the banner.
const ICON: f32 = 64.0;
const RING: f32 = 3.0;
/// The wide card's width.
const WIDE: f32 = 432.0;
/// The banner's colour until the icon's is known: `GUILD_PROFILE_BANNER`.
const PLAIN: u32 = 0x5865f2;

/// The invite `code` in a message this account sent, or someone else; none
/// for a link that invites to no server.
pub(super) fn card<'a>(ctx: Ctx<'a>, own: bool, code: &'a str) -> Option<Element<'a, Message>> {
    match ctx.state.inline_invites.get(code)? {
        InlineInvite::NotAServer => None,
        InlineInvite::Loading => Some(loading(ctx)),
        InlineInvite::Invalid => Some(invalid(ctx, own)),
        InlineInvite::Valid(preview) => Some(server(ctx, preview, code)),
    }
}

/// The line round a card, and its ground.
fn edge(ctx: Ctx<'_>) -> (Color, Color) {
    let theme = ctx.look.theme;
    (
        theme.ink(0x242429, 0x0a0a0c),
        theme.ink(0x313137, 0x26262a),
    )
}

fn wide<'a>(ctx: Ctx<'a>, title: &'static str, body: Element<'a, Message>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let (ground, line) = edge(ctx);
    container(
        column![
            text(title)
                .size(14)
                .line_height(iced::Pixels(18.0))
                .font(MEDIUM)
                .color(theme.muted),
            body,
        ]
        .spacing(12),
    )
    .padding(17)
    .max_width(WIDE)
    .width(Length::Fill)
    .style(move |_| crate::style::outlined(ground, line, 8.0))
    .into()
}

fn loading<'a>(ctx: Ctx<'a>) -> Element<'a, Message> {
    let raised = ctx.look.theme.raised;
    let block = |width: f32, height: f32, radius: f32| {
        container(Space::new())
            .width(width)
            .height(height)
            .style(move |_| crate::style::rounded(raised, radius))
    };
    wide(
        ctx,
        tr("Resolving Invite"),
        row![block(48.0, 48.0, 12.0), block(160.0, 16.0, 8.0)]
            .spacing(16)
            .align_y(Alignment::Center)
            .into(),
    )
}

fn invalid<'a>(ctx: Ctx<'a>, own: bool) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    // Discord's client words it by who sent the invite.
    let (title, ask) = if own {
        (
            tr("You sent an invite, but"),
            tr("Try sending a new invite"),
        )
    } else {
        (tr("You've been invited, but"), tr("Ask for a new invite"))
    };
    let red = theme.danger_text;
    let wash = Color {
        a: 0.12,
        ..crate::style::hex(0xd22d39)
    };
    let icon = container(ctx.look.glyph(Icon::Envelope, 26, red))
        .center(48)
        .style(move |_| container::Style {
            background: Some(wash.into()),
            border: iced::Border {
                color: wash,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        });
    wide(
        ctx,
        title,
        row![
            icon,
            column![
                text(tr("Invalid Invite"))
                    .size(16)
                    .line_height(iced::Pixels(20.0))
                    .font(MEDIUM)
                    .color(red),
                text(ask)
                    .size(14)
                    .line_height(iced::Pixels(16.0))
                    .color(theme.secondary),
            ]
            .spacing(4),
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into(),
    )
}

fn server<'a>(ctx: Ctx<'a>, preview: &'a InvitePreview, code: &'a str) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let state = ctx.state;
    let member = state
        .servers
        .iter()
        .any(|server| server.id == preview.server);
    let (ground, line) = edge(ctx);
    let tint = preview
        .icon
        .as_deref()
        .map_or(Some(PLAIN), |url| ctx.avatar_colour(url))
        .unwrap_or(PLAIN);
    // The icon hangs 36 px under the banner.
    let top = column![
        Pic::new(banner(tint), BANNER).radius_each([15.0, 15.0, 0.0, 0.0]),
        Space::new().height(36),
    ];
    let ring = theme.ink(0x242429, 0x17171a);
    let side = ICON + 2.0 * RING;
    let icon = container(ctx.avatar_drawn(
        preview.icon.as_deref(),
        &preview.name,
        &preview.server,
        ICON,
        ICON * 0.3,
        1.0,
    ))
    .padding(RING)
    .style(move |_| crate::style::rounded(ring, side * 0.3));
    let count = |dot: Color, words: String| {
        row![
            container(Space::new().width(8).height(8))
                .style(move |_| crate::style::rounded(dot, 4)),
            text(words)
                .size(14)
                .line_height(iced::Pixels(18.0))
                .color(theme.secondary),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    };
    let mut counts = row![].spacing(8);
    if let Some(online) = preview.online {
        counts = counts.push(count(
            theme.live,
            i18n::fill(tr("{} Online"), &[&grouped(online)]),
        ));
    }
    if let Some(members) = preview.members {
        let words = if members == 1 {
            tr("{} Member")
        } else {
            tr("{} Members")
        };
        counts = counts.push(count(
            theme.ink(0xa0a0a9, 0x9f9fa8),
            i18n::fill(words, &[&grouped(members)]),
        ));
    }
    let quiet = |words: String| {
        text(words)
            .size(14)
            .line_height(iced::Pixels(18.0))
            .font(REGULAR)
            .color(theme.secondary)
    };
    let mut head = column![
        ctx.cover(
            crate::privacy::Detail::Servers,
            crate::elide::elide(preview.name.as_str())
                .size(16)
                .line_height(20.0)
                .font(SEMIBOLD)
                .color(theme.strong()),
        ),
        counts,
    ];
    // A snowflake's first 42 bits are when the server was made.
    if let Some(made) = yapfast_core::discord::parse_server(&preview.server)
        .and_then(|id| id.parse::<u64>().ok())
        .map(|id| ((id >> 22) + 1_420_070_400_000) / 1000)
    {
        head = head.push(quiet(i18n::fill(
            tr("Est. {}"),
            &[&yapfast_core::clock::month(made)],
        )));
    }
    if ctx.layout.extras.on(crate::extras::BETTER_INVITES) {
        if let Some((user, name, picture)) = &preview.inviter {
            let words = if state.discord_user.as_ref() == Some(user) {
                tr("You sent this invite").to_owned()
            } else {
                i18n::fill(tr("{} invited you"), &[name])
            };
            head = head.push(
                iced::widget::mouse_area(
                    row![
                        ctx.avatar(Some(picture), name, 16.0, 8.0, 1.0),
                        quiet(words)
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::Timeline(crate::timeline::Event::OpenPerson(
                    user.clone(),
                ))),
            );
        }
        head = head.push(quiet(match preview.ends {
            Some(ends) => i18n::fill(
                tr("Ends {}"),
                &[&yapfast_core::clock::calendar(
                    ends,
                    yapfast_core::clock::now_ms() / 1000,
                    ctx.layout.prefs.twelve_hour(),
                )],
            ),
            None => tr("Never ends").to_owned(),
        }));
    }
    let join = controls::action(
        theme,
        if member { tr("Go to Server") } else { tr("Join") },
        controls::Kind::Success,
        Some(Message::Timeline(crate::timeline::Event::AcceptInvite(
            code.to_owned(),
        ))),
    )
    .small()
    .edged(8.0, theme.wash(0.08))
    .wide(32.0);
    let body = column![
        stack![
            top,
            container(ctx.private_shape(crate::privacy::Detail::Servers, icon, 20.0))
                .padding(Padding::ZERO.left(16).top(BANNER.height - 34.0)),
        ],
        container(head).padding(Padding {
            top: 8.0,
            right: 16.0,
            bottom: 16.0,
            left: 16.0,
        }),
        container(join).padding(Padding {
            top: 0.0,
            right: 16.0,
            bottom: 16.0,
            left: 16.0,
        }),
    ];
    container(body)
        .padding(1)
        .width(WIDTH)
        .style(move |_| crate::style::outlined(ground, line, 16.0))
        .into()
}

/// The banner of a server without one of its own: a glow of a lighter `tint`
/// from under its middle, as `radial-gradient(105.43% 127.05% at 50.1%
/// 127.05%, …)` paints it.
fn banner(tint: u32) -> iced::advanced::image::Handle {
    thread_local! {
        static MADE: RefCell<HashMap<u32, iced::advanced::image::Handle>> =
            RefCell::new(HashMap::new());
    }
    if let Some(made) = MADE.with_borrow(|made| made.get(&tint).cloned()) {
        return made;
    }
    let (width, height) = (BANNER.width as u32, BANNER.height as u32);
    let part = |shift: u32| (tint >> shift & 0xff) as u8;
    let far = [part(16), part(8), part(0)];
    let near = brightened(far, 1.75);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let across = (x as f32 + 0.5 - 0.501 * BANNER.width) / (1.0543 * BANNER.width);
            let down = (y as f32 + 0.5 - 1.2705 * BANNER.height) / (1.2705 * BANNER.height);
            let away = across.hypot(down);
            let share = ((away - 0.2065) / (0.8516 - 0.2065)).clamp(0.0, 1.0);
            for (near, far) in near.iter().zip(far) {
                let mixed = f32::from(*near) + (f32::from(far) - f32::from(*near)) * share;
                pixels.push(mixed.round() as u8);
            }
            pixels.push(255);
        }
    }
    crate::canvas::to_native(&mut pixels);
    let made = iced::advanced::image::Handle::from_rgba(width, height, pixels);
    MADE.with_borrow_mut(|kept| {
        if kept.len() >= 32 {
            kept.clear();
        }
        kept.insert(tint, made.clone());
    });
    made
}

/// `colour` lighter by `steps` of 18 in CIE Lab's lightness, as chroma.js's
/// `brighten` makes it.
fn brightened(colour: [u8; 3], steps: f32) -> [u8; 3] {
    const WHITE: [f32; 3] = [0.950_47, 1.0, 1.088_83];
    let linear = colour.map(|part| {
        let part = f32::from(part) / 255.0;
        if part <= 0.04045 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    let [r, g, b] = linear;
    let xyz = [
        0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b,
        0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b,
        0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b,
    ];
    let bend = |value: f32| {
        if value > 0.008_856_452 {
            value.cbrt()
        } else {
            value / 0.128_418_55 + 4.0 / 29.0
        }
    };
    let [x, y, z] = std::array::from_fn(|at| bend(xyz[at] / WHITE[at]));
    let (l, a, b) = (116.0 * y - 16.0 + 18.0 * steps, 500.0 * (x - y), 200.0 * (y - z));
    let y = (l + 16.0) / 116.0;
    let unbend = |value: f32| {
        if value > 6.0 / 29.0 {
            value.powi(3)
        } else {
            0.128_418_55 * (value - 4.0 / 29.0)
        }
    };
    let x = WHITE[0] * unbend(y + a / 500.0);
    let z = WHITE[2] * unbend(y - b / 200.0);
    let y = WHITE[1] * unbend(y);
    [
        3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z,
        -0.969_266 * x + 1.876_010_8 * y + 0.041_556 * z,
        0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z,
    ]
    .map(|part| {
        let part = if part <= 0.003_130_8 {
            12.92 * part
        } else {
            1.055 * part.powf(1.0 / 2.4) - 0.055
        };
        (part.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Discord's client paints its banner (measured there).
    #[test]
    fn a_banner_is_lit_as_discords() {
        let [r, g, b] = brightened([228, 132, 132], 1.75);
        for (made, theirs) in [(r, 255), (g, 219), (b, 217)] {
            assert!(i32::from(made).abs_diff(theirs) <= 2, "{r} {g} {b}");
        }
    }
}
