//! The sign-in page as Discord's client has it, measured from it: its card
//! over its picture of space, the form on the left and the code to scan on the
//! right, then two-factor authentication's card in its place. It's in the
//! colours of Discord's dark theme whichever the window has.

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Rectangle, Shadow, Size, Vector,
    widget::{Space, button, column, container, rich_text, row, span, stack, text, text_input},
};
use yapfast_core::{
    application::{DiscordLink, SignInMethod},
    i18n::tr,
};

use super::{CODE, Event, Ground, NAME, PASSWORD};
use crate::{
    app::Message,
    ctx::Ctx,
    fonts::{MEDIUM, REGULAR, SEMIBOLD},
    pictures::Icon,
    style::{hex, rounded},
    widgets::Pic,
};

const CARD: Color = Color::from_rgb8(0x24, 0x24, 0x29);
const STRONG: Color = Color::from_rgb8(0xfb, 0xfb, 0xfb);
const WORDS: Color = Color::from_rgb8(0xef, 0xef, 0xf1);
const MUTED: Color = Color::from_rgb8(0x96, 0x97, 0x9e);
const LINK: Color = Color::from_rgb8(0x79, 0x8d, 0xf9);
const WRONG: Color = Color::from_rgb8(0xf8, 0x7e, 0x7a);
const ACCENT: Color = Color::from_rgb8(0x58, 0x65, 0xf2);
const ACCENT_LIT: Color = Color::from_rgb8(0x44, 0x52, 0xbb);
/// The email field's edge while it has the keys; the others' is the accent's.
const FOCUS: Color = Color::from_rgb8(0x4d, 0x96, 0xee);
const PLACEHOLDER: Color = Color::from_rgb8(0x80, 0x81, 0x8a);
const FIELD: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.122 };
const EDGE: Color = Color::from_rgba8(0x96, 0x96, 0xa0, 0.2);

/// The picture behind it, and the app's name on it.
const GROUND: &[u8] = include_bytes!("../../../../assets/images/login.webp");
const WORDMARK: &str = include_str!("../../../../assets/icons/app/wordmark.svg");
const CODE_LOGO: &[u8] = include_bytes!("../../../../assets/icons/app/qr-logo.png");

fn said(event: Event) -> Message {
    Message::SignIn(event)
}

/// The whole page, over the window's bar too.
pub fn view<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    let room = cx.look.window;
    let window = Size::new(room.width, room.height + crate::window_bar::HEIGHT);
    let mut page = stack![].width(Length::Fill).height(Length::Fill);
    if let Some(ground) = ground(cx, window) {
        page = page
            .push(Pic::new(ground.picture, window))
            .push(container(Pic::new(ground.name, Size::new(124.0, 24.0))).padding(48));
    }
    let form = &cx.state.sign_in;
    let card = if form.methods.is_empty() {
        both(cx)
    } else if cx.sign_in.ways {
        ways(cx)
    } else {
        code(cx)
    };
    // That the GPU failed to start shows here too, above the card.
    let card = column![]
        .push(crate::banners::gpu_banner(cx))
        .push(card)
        .spacing(16)
        .align_x(Alignment::Center);
    page.push(container(card).center(Length::Fill)).into()
}

/// The picture at the window's size, its top left kept as Discord keeps it.
fn ground(cx: Ctx<'_>, window: Size) -> Option<Ground> {
    let scale = cx.look.icons.scale();
    let size = (
        (window.width * scale).round().max(1.0) as u32,
        (window.height * scale).round().max(1.0) as u32,
    );
    let mut kept = cx.sign_in.ground.borrow_mut();
    if let Some(ground) = kept.as_ref().filter(|ground| ground.size == size) {
        return Some(ground.clone());
    }
    let whole = image::load_from_memory_with_format(GROUND, image::ImageFormat::WebP)
        .ok()?
        .into_rgb8();
    // Covers the window, scaled alike both ways.
    let (across, down) = whole.dimensions();
    let share = (size.0 as f32 / across as f32).max(size.1 as f32 / down as f32);
    let (across, down) = (
        ((size.0 as f32 / share).round() as u32).clamp(1, across),
        ((size.1 as f32 / share).round() as u32).clamp(1, down),
    );
    let part = image::imageops::crop_imm(&whole, 0, 0, across, down).to_image();
    let fitted = image::imageops::resize(
        &part,
        size.0,
        size.1,
        image::imageops::FilterType::Triangle,
    );
    let mut pixels = Vec::with_capacity(size.0 as usize * size.1 as usize * 4);
    for pixel in fitted.pixels() {
        pixels.extend([pixel[0], pixel[1], pixel[2], 255]);
    }
    crate::paint::to_native(&mut pixels);
    let mark = image::load_from_memory_with_format(CODE_LOGO, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (across, down) = mark.dimensions();
    let mut mark = mark.into_raw();
    crate::paint::to_native(&mut mark);
    let handle = iced::advanced::image::Handle::from_rgba;
    let ground = Ground {
        size,
        picture: handle(size.0, size.1, pixels),
        name: crate::canvas::handle(crate::canvas::svg_fitted(
            WORDMARK,
            (124.0 * scale).round() as u32,
            (24.0 * scale).round() as u32,
        )),
        mark: handle(across, down, mark),
    };
    *kept = Some(ground.clone());
    Some(ground)
}

/// A card `width` wide.
fn card<'a>(inside: impl Into<Element<'a, Message>>, width: f32) -> Element<'a, Message> {
    container(inside)
        .width(width)
        .style(|_| container::Style {
            shadow: Shadow {
                color: Color { a: 0.2, ..Color::BLACK },
                offset: Vector::new(0.0, 2.0),
                blur_radius: 10.0,
            },
            ..rounded(CARD, 8)
        })
        .into()
}

/// The form, and the code beside it.
fn both<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    card(
        container(
            row![form(cx), scan(cx)]
                .spacing(64)
                .align_y(Alignment::Center),
        )
        .padding(32),
        784.0,
    )
}

/// A field's name over it.
fn named<'a>(words: &'a str) -> Element<'a, Message> {
    row![
        text(words).size(16).font(MEDIUM).color(STRONG),
        text("*").size(16).color(WRONG)
    ]
    .spacing(4)
    .height(20)
    .into()
}

/// What's wrong with a field, under it.
fn wrong<'a>(cx: Ctx<'a>, words: &'a str) -> Element<'a, Message> {
    container(
        row![
            cx.look.glyph(Icon::CircleError, 16, WRONG),
            text(words).size(12).color(WRONG)
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::ZERO.top(4))
    .into()
}

/// A field `height` tall, edged by `focus` while it has the keys, twice as
/// thick as `thick` says.
fn field<'a>(
    id: &'static str,
    placeholder: &str,
    value: &str,
    height: f32,
    (focus, thick): (Color, f32),
    wrong: bool,
) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .id(id)
        .size(16)
        .line_height(iced::Pixels(20.0))
        .padding([(height - 20.0) / 2.0, 12.0])
        .style(move |_, status| {
            let (color, width) = match status {
                _ if wrong => (WRONG, 2.0),
                text_input::Status::Focused { .. } => (focus, thick),
                _ => (EDGE, 1.0),
            };
            text_input::Style {
                background: FIELD.into(),
                border: Border {
                    color,
                    width,
                    radius: 8.0.into(),
                },
                icon: STRONG,
                placeholder: PLACEHOLDER,
                value: WORDS,
                selection: Color { a: 0.6, ..ACCENT },
            }
        })
}

/// Words that do something, in the links' blue.
fn link<'a>(words: &'a str, event: Event) -> Element<'a, Message> {
    button(text(words).size(14).font(REGULAR))
        .padding(0)
        .on_press(said(event))
        .style(|_, _| button::Style {
            text_color: LINK,
            ..Default::default()
        })
        .into()
}

/// A wide button, 40 px tall: the accent's or the quiet one.
fn wide<'a>(words: &'a str, quiet: bool, press: Option<Event>, busy: bool) -> Element<'a, Message> {
    let off = press.is_none() && !busy;
    let words: Element<'a, Message> = if busy {
        crate::typing::dots(Color::WHITE)
    } else {
        text(words).size(16).font(MEDIUM).into()
    };
    let faint = move |color: Color| Color {
        a: if off { color.a * 0.5 } else { color.a },
        ..color
    };
    button(container(words).center(Length::Fill))
        .padding(0)
        .width(Length::Fill)
        .height(40)
        .on_press_maybe(press.map(said))
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let (ground, ink, edge) = if quiet {
                (
                    Color::from_rgba8(0x94, 0x94, 0x9c, if lit { 0.2 } else { 0.12 }),
                    STRONG,
                    Color::from_rgba8(0x99, 0x99, 0x99, 0.039),
                )
            } else {
                (
                    if lit { ACCENT_LIT } else { ACCENT },
                    Color::WHITE,
                    Color { a: 0.08, ..Color::WHITE },
                )
            };
            button::Style {
                background: Some(faint(ground).into()),
                text_color: faint(ink),
                border: Border {
                    color: faint(edge),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        })
        .into()
}

/// "Welcome back!" and the form.
fn form<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    let (state, held) = (&cx.state.sign_in, cx.sign_in);
    let centred = |words: text::Text<'a>| words.width(Length::Fill).align_x(Alignment::Center);
    let mut form = column![
        centred(text(tr("Welcome back!")).size(24).font(SEMIBOLD).color(STRONG)),
        Space::new().height(8),
        centred(
            text(tr("We're so excited to see you again!"))
                .size(16)
                .color(WORDS)
        ),
        Space::new().height(20),
        named(tr("Email or Phone Number")),
        Space::new().height(8),
        field(NAME, "", &held.name, 44.0, (FOCUS, 1.0), state.login.is_some())
            .on_input(|text| said(Event::Name(text)))
            .on_submit(said(Event::LogIn)),
    ]
    .width(416);
    if let Some(words) = &state.login {
        form = form.push(wrong(cx, words));
    }
    let password = field(
        PASSWORD,
        "",
        &held.password,
        40.0,
        (ACCENT, 2.0),
        state.password.is_some(),
    )
    .secure(!held.reveal)
    .padding(Padding {
        top: 10.0,
        right: 44.0,
        bottom: 10.0,
        left: 12.0,
    })
    .on_input(|text| said(Event::Password(text)))
    .on_submit(said(Event::LogIn));
    let eye = button(
        container(cx.look.glyph(
            if held.reveal { Icon::EyeOff } else { Icon::Eye },
            16,
            STRONG,
        ))
        .center(32),
    )
    .padding(0)
    .on_press(said(Event::Reveal))
    .style(|_, status| button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then(|| Color::from_rgba8(0x97, 0x97, 0x9f, 0.12).into()),
        border: Border::default().rounded(4),
        ..Default::default()
    });
    form = form
        .push(Space::new().height(20))
        .push(named(tr("Password")))
        .push(Space::new().height(8))
        .push(stack![
            password,
            container(eye)
                .align_right(Length::Fill)
                .padding(Padding::ZERO.top(4).right(5)),
        ]);
    if let Some(words) = &state.password {
        form = form.push(wrong(cx, words));
    }
    // A link's line is 19 px, its words 1 px down in it.
    let line = |words: Element<'a, Message>, top: f32| {
        container(words).height(19).padding(Padding::ZERO.top(top))
    };
    form = form
        .push(Space::new().height(4))
        .push(line(
            link(tr("Forgot your password?"), Event::Forgot),
            1.0,
        ))
        .push(Space::new().height(20))
        .push(wide(
            tr("Log In"),
            false,
            (!state.busy).then_some(Event::LogIn),
            state.busy,
        ))
        .push(Space::new().height(8))
        .push(
            row![
                line(
                    text(tr("Need an account?")).size(14).color(MUTED).into(),
                    2.0
                ),
                line(link(tr("Register"), Event::Register), 1.0),
            ]
            .spacing(4),
        );
    if let Some(words) = &state.error {
        form = form.push(wrong(cx, words));
    }
    form.into()
}

/// The code to scan and what to do with it, or who scanned it.
fn scan<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    let held = cx.sign_in;
    let centred = |words: text::Text<'a>| words.width(Length::Fill).align_x(Alignment::Center);
    let link_state = cx.state.discord_link.as_ref();
    let spinner = || Element::from(crate::widgets::cubes::cubes(hex(0x7487f8), held.since));
    if let Some(DiscordLink::Scanned(name)) = link_state {
        return column![
            centred(text(tr("Check your phone!")).size(24).font(SEMIBOLD).color(STRONG)),
            Space::new().height(8),
            centred(
                text(yapfast_core::i18n::fill(tr("Logging in as {}"), &[name]))
                    .size(16)
                    .color(WORDS)
            ),
            Space::new().height(16),
            link(tr("Not me, start over"), Event::StartOver),
        ]
        .align_x(Alignment::Center)
        .width(240)
        .into();
    }
    if link_state == Some(&DiscordLink::Checking) {
        return container(spinner()).center_x(240).into();
    }
    let square: Element<'a, Message> = match &held.code {
        Some((_, code, side)) => {
            let mut face = stack![Pic::square(code.clone(), *side).radius(4.0)];
            if let Some(ground) = held.ground.borrow().as_ref() {
                face = face.push(container(Pic::square(ground.mark.clone(), 50.0)).center(*side));
            }
            face.into()
        }
        None => container(spinner()).center(176).into(),
    };
    // What went wrong takes the words' place.
    let trouble = match link_state {
        Some(DiscordLink::Failed(words)) => Some(words.as_str()),
        Some(DiscordLink::Captcha(_)) => Some(tr("Solve the captcha in your browser")),
        _ => None,
    };
    let words: Element<'a, Message> = match trouble {
        Some(words) => centred(text(words).size(16).color(WRONG)).into(),
        None => rich_text::<Message, Message, _, _>(vec![
            span(tr("Scan this with the ")).color(WORDS),
            span(tr("Discord mobile app")).font(SEMIBOLD).color(WORDS),
            span(tr(" to log in instantly.")).color(WORDS),
        ])
        .size(16)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .into(),
    };
    column![
        square,
        Space::new().height(32),
        centred(
            text(tr("Log in with QR Code"))
                .size(24)
                .font(SEMIBOLD)
                .color(STRONG)
        ),
        Space::new().height(8),
        words,
        Space::new().height(8),
        link(tr("Or sign in with a passkey"), Event::Passkey),
        Space::new().height(8),
    ]
    .align_x(Alignment::Center)
    .width(240)
    .into()
}

/// The two-factor card: its heading, what's in it, and the X back.
fn factor<'a>(
    cx: Ctx<'a>,
    more: Option<Element<'a, Message>>,
    inside: Element<'a, Message>,
) -> Element<'a, Message> {
    let close = button(container(cx.look.glyph(Icon::X, 20, hex(0xabacb2))).center(40))
        .padding(0)
        .on_press(said(Event::Leave))
        .style(|_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| Color::from_rgba8(0x97, 0x97, 0x9f, 0.12).into()),
            border: Border::default().rounded(8),
            ..Default::default()
        });
    let mut head = column![
        text(tr("Multi-Factor Authentication"))
            .size(24)
            .font(SEMIBOLD)
            .color(STRONG)
    ]
    .spacing(8);
    head = head.push(more);
    card(
        stack![
            column![
                container(head).padding(Padding {
                    top: 24.0,
                    right: 24.0,
                    bottom: 0.0,
                    left: 24.0
                }),
                inside
            ],
            container(close)
                .align_right(Length::Fill)
                .padding(Padding::ZERO.top(12).right(12)),
        ],
        480.0,
    )
}

/// The code asked for, by the way chosen.
fn code<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    let (state, held) = (&cx.state.sign_in, cx.sign_in);
    let (name, hint) = match state.methods.get(held.method) {
        Some(SignInMethod::Backup) => (tr("Enter Discord Backup Code"), tr("8-digit backup code")),
        Some(SignInMethod::Text) => (
            tr("Enter the 6 digit code we sent to your phone."),
            tr("6-digit authentication code"),
        ),
        _ => (tr("Enter Discord Auth Code"), tr("6-digit authentication code")),
    };
    let centred = |words: text::Text<'a>| words.width(Length::Fill).align_x(Alignment::Center);
    let mut inside = column![
        centred(text(name).size(16).font(MEDIUM).color(STRONG)),
        Space::new().height(8),
        field(CODE, hint, &held.code_text, 40.0, (ACCENT, 2.0), false)
            .on_input(|text| said(Event::Code(text)))
            .on_submit(said(Event::Confirm)),
    ];
    if let Some(words) = &state.error {
        inside = inside
            .push(Space::new().height(8))
            .push(centred(text(words).size(14).color(WRONG)));
    }
    let mut foot = column![].spacing(8);
    if state.methods.len() > 1 {
        foot = foot.push(wide(
            tr("Verify with something else"),
            true,
            Some(Event::Ways),
            false,
        ));
    }
    foot = foot.push(wide(
        tr("Confirm"),
        false,
        (!state.busy && !held.code_text.trim().is_empty()).then_some(Event::Confirm),
        state.busy,
    ));
    factor(
        cx,
        None,
        column![
            container(inside).padding(24),
            container(foot).padding(Padding {
                top: 0.0,
                right: 24.0,
                bottom: 24.0,
                left: 24.0
            }),
        ]
        .into(),
    )
}

/// The ways to confirm it, to choose from.
fn ways<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    let mut list = column![].spacing(8);
    for (at, way) in cx.state.sign_in.methods.iter().enumerate() {
        let words = match way {
            SignInMethod::App => tr("Use your authenticator app"),
            SignInMethod::Backup => tr("Use a backup code"),
            SignInMethod::Text => tr("Use a code sent to your phone"),
        };
        list = list.push(
            button(
                row![
                    text(words)
                        .size(16)
                        .font(SEMIBOLD)
                        .color(WORDS)
                        .width(Length::Fill),
                    cx.look.glyph(Icon::ChevronRight, 20, hex(0xabacb2)),
                ]
                .align_y(Alignment::Center)
                .height(Length::Fill),
            )
            .padding(Padding::ZERO.left(17).right(17))
            .width(Length::Fill)
            .height(52)
            .on_press(said(Event::Way(at)))
            .style(|_, status| {
                let edge = Color::from_rgba8(0x94, 0x94, 0x9c, 0.122);
                button::Style {
                    background: Some(
                        if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                            edge
                        } else {
                            Color::from_rgb8(0x20, 0x20, 0x24)
                        }
                        .into(),
                    ),
                    border: Border {
                        color: edge,
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }
            }),
        );
    }
    let more = text(tr("This extra step shows it's really you."))
        .size(20)
        .font(SEMIBOLD)
        .color(STRONG);
    factor(
        cx,
        Some(more.into()),
        container(list)
            .padding(Padding {
                top: 24.0,
                right: 24.0,
                bottom: 32.0,
                left: 24.0,
            })
            .into(),
    )
}
