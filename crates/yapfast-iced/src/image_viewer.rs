//! A message's picture shown large over the window: the core's full picture
//! once it comes (its preview until then, at the size it opened at, so the
//! full one only sharpens it), fitted beside the bars, its name and place
//! among the message's pictures above, Zoom In, Save and Close, round
//! buttons either side and the arrow keys stepping through the message's
//! pictures, and a note while the full one loads or why it can't. A click
//! on the picture zooms it in about that point and another fits it back
//! (`media_zoom`). A right click offers what the message's menu does for
//! it. Escape, Close or a click outside closes it. An avatar or a server's
//! icon opens here too, at 512 px, let go of as it closes.
//!
//! Saving a file, from here, a file's card or a menu, asks where with the
//! system's dialog, suggesting only the file's own name.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{
    Alignment, Color, Element, Length, Padding, Size, Task,
    widget::{Space, button, container, row, text},
};
use yapfast_core::{
    application::{Action, AppState},
    chat::{self, Attachment, Picture},
    i18n::tr,
    links,
};

use crate::{
    app::{App, Message},
    ctx::{Ctx, Cx, Focus, Request},
    media::{Fit, Shot},
    media_zoom::{self, PictureZoom},
    menus::{Menu, MenuAct, MenuRow},
    pictures::Icon,
    style::rounded,
    viewer::{GROUND, Viewer},
    widgets::RightPress,
};

/// The dark over the window under what's viewed.
const DARK: Color = Color::from_rgba(0.0, 0.0, 0.0, 0.92);
/// The window's own title bar, which the viewer's room lies under; Discord
/// counts from the window's top.
const BAR: f32 = crate::window_bar::HEIGHT;
/// The buttons' and the bar's height, and how far they stand in from the
/// window's sides.
const BUTTON: f32 = 40.0;
const SIDE: f32 = 24.0;
/// The other pictures' small ones.
const SMALL: f32 = 40.0;
const SMALL_GAP: f32 = 2.0;

#[derive(Clone, Debug)]
pub enum Event {
    /// A message's picture clicked: the message's item, the attachment.
    Open(String, usize),
    OpenAvatar(String, String),
    /// A picture waiting in the composer clicked: its file. Its full one was
    /// read.
    OpenFile(std::path::PathBuf),
    FileCame(std::path::PathBuf, Option<Arc<Picture>>),
    /// One of the message's pictures, by its attachment.
    Pick(usize),
    /// Send the message on, open the picture in the browser, or more.
    Forward,
    Browse,
    More,
    AvatarWaited(Instant),
    Close,
    Step(isize),
    /// Zoom In or Out, by the bar's button or a click on the picture, or
    /// a drag or the wheel moving it while zoomed.
    Zoom(media_zoom::Picture, media_zoom::Room),
    /// The zoom that began then has finished moving.
    ZoomSettled(Instant),
    /// Save a message's attachment, or copy its picture.
    Save(String, usize),
    Copy(String, usize),
    /// A right click on a message's picture or video, in the timeline or
    /// here: its menu at the pointer.
    Menu(String, usize, bool),
    /// Where Save's dialog said to put the attachment.
    Saved(String, usize, Option<std::path::PathBuf>),
    /// The folder for every file of a message, once picked.
    SavedAll(String, Option<std::path::PathBuf>),
    /// A message's GIF's star: adds it to the favourite GIFs or takes it
    /// out.
    FavoriteGif(String, usize),
    /// The pointer came onto a GIF's star: the favourites are asked for,
    /// if they haven't come.
    WantFavorites,
}

/// What the window keeps of the viewer: the size it opened at, for its
/// message's item and attachment, which the full picture coming keeps.
#[derive(Default)]
pub struct Viewed {
    pub size: Option<(String, usize, Size)>,
    zoom: PictureZoom,
    avatar: Option<Avatar>,
    file: Option<Waiting>,
}

/// A picture still in the composer: its file, how large it is, and the
/// picture once it's read.
struct Waiting {
    path: std::path::PathBuf,
    size: Size,
    full: Option<Arc<Picture>>,
}

struct Avatar {
    title: String,
    preview: String,
    url: String,
    opened: Instant,
    waited: bool,
}

fn avatar_url(url: &str) -> String {
    let Some((base, size)) = url.rsplit_once("?size=") else {
        return url.to_owned();
    };
    if size.parse::<u32>().is_err() || !(base.contains("/avatars/") || base.contains("/icons/")) {
        return url.to_owned();
    }
    let suffix = format!("?size={}", chat::VIEW_AVATAR_SIDE);
    let large = format!("{base}{suffix}");
    let image = chat::moving_banner(&large).unwrap_or(large);
    format!("{image}{}", chat::VIEW_AVATAR)
}

impl Viewed {
    pub fn is_open(&self, state: &AppState) -> bool {
        self.avatar.is_some() || self.file.is_some() || state.viewer.is_some()
    }

    /// Whether the picture shown is zoomed in.
    #[cfg(test)]
    pub fn zoomed(&self) -> bool {
        self.zoom.zoomed()
    }

    pub fn avatar_urls(&self) -> impl Iterator<Item = &str> {
        self.avatar
            .iter()
            .flat_map(|avatar| [avatar.url.as_str(), avatar.preview.as_str()])
    }

    fn close_avatar(&mut self, cx: &mut Cx<'_>) {
        if let Some(avatar) = self.avatar.take()
            && avatar.url.ends_with(chat::VIEW_AVATAR)
        {
            cx.dispatch(Action::ReleaseAvatarPicture(avatar.url));
        }
    }

    /// What's done in the viewer; Save and a picture's menu are the
    /// root's (`App::image_event`).
    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        match event {
            Event::Open(item, index) => {
                self.close_avatar(cx);
                self.zoom = PictureZoom::default();
                cx.dispatch(Action::ViewImage { item, index });
                return iced::widget::operation::focus(crate::app::NOBODY);
            }
            Event::OpenFile(path) => {
                self.close_avatar(cx);
                self.zoom = PictureZoom::default();
                let size = chat::picture_file_size(&path)
                    .map_or(Size::new(1600.0, 900.0), |(width, height)| {
                        Size::new(width as f32, height as f32)
                    });
                self.file = Some(Waiting {
                    path: path.clone(),
                    size,
                    full: None,
                });
                return Task::batch([
                    iced::widget::operation::focus(crate::app::NOBODY),
                    Task::perform(
                        async move {
                            let read = path.clone();
                            let picture = tokio::task::spawn_blocking(move || {
                                chat::view_picture_file(&read).map(Arc::new)
                            })
                            .await
                            .ok()
                            .flatten();
                            (path, picture)
                        },
                        |(path, picture)| Message::Image(Event::FileCame(path, picture)),
                    ),
                ]);
            }
            Event::FileCame(path, picture) => {
                if let Some(file) = self.file.as_mut().filter(|file| file.path == path) {
                    file.full = picture;
                }
            }
            Event::Pick(index) => {
                let state = cx.state();
                let Some(viewer) = state.viewer.as_ref() else {
                    return Task::none();
                };
                let images: Vec<usize> = pictures_of(state, viewer);
                let at = |index: usize| images.iter().position(|known| *known == index);
                if let (Some(from), Some(to)) = (at(viewer.index), at(index)) {
                    return self.update(Event::Step(to as isize - from as isize), cx);
                }
            }
            Event::OpenAvatar(title, preview) => {
                self.close_avatar(cx);
                if cx.state().viewer.is_some() {
                    cx.dispatch(Action::CloseImage);
                }
                self.zoom = PictureZoom::default();
                let url = avatar_url(&preview);
                let opened = Instant::now();
                let waited = cx.state().preview;
                cx.dispatch(Action::LoadPicturesFirst(vec![url.clone()]));
                self.avatar = Some(Avatar {
                    title,
                    preview,
                    url,
                    opened,
                    waited,
                });
                let focus = iced::widget::operation::focus(crate::app::NOBODY);
                if waited {
                    return focus;
                }
                return Task::batch([
                    focus,
                    crate::after(
                        Duration::from_secs(12),
                        Message::Image(Event::AvatarWaited(opened)),
                    ),
                ]);
            }
            Event::AvatarWaited(opened) => {
                if let Some(avatar) = self
                    .avatar
                    .as_mut()
                    .filter(|avatar| avatar.opened == opened)
                {
                    avatar.waited = true;
                }
            }
            Event::Close => {
                if self.file.take().is_some() {
                } else if self.avatar.is_some() {
                    self.close_avatar(cx);
                } else {
                    cx.dispatch(Action::CloseImage);
                }
                self.size = None;
                self.zoom = PictureZoom::default();
                cx.request(Request::Focus(Focus::Default));
            }
            Event::Step(step) => {
                if self.avatar.is_some() || self.file.is_some() || step == 0 {
                    return Task::none();
                }
                let before = cx.state().viewer.as_ref().map(|viewer| viewer.index);
                cx.dispatch(Action::StepImage(step));
                if before != cx.state().viewer.as_ref().map(|viewer| viewer.index) {
                    self.zoom = PictureZoom::default();
                }
            }
            Event::Zoom(change, room) => {
                self.zoom.apply(change, room, !cx.layout.reduced_motion());
            }
            Event::ZoomSettled(start) => self.zoom.settle(start),
            Event::Saved(item, index, path) => {
                if let Some(path) = path {
                    cx.dispatch(Action::SaveAttachment { item, index, path });
                }
            }
            Event::SavedAll(item, folder) => {
                if let Some(folder) = folder
                    && let Some(message) = cx.state().message(&item)
                {
                    let places: Vec<usize> = crate::extra_acts::files(message).collect();
                    let names: Vec<String> = places
                        .iter()
                        .map(|&at| suggested_name(&message.attachments[at].name))
                        .collect();
                    let paths = crate::extra_acts::free_names(&folder, &names);
                    for (index, path) in places.into_iter().zip(paths) {
                        cx.dispatch(Action::SaveAttachment {
                            item: item.clone(),
                            index,
                            path,
                        });
                    }
                }
            }
            Event::Copy(item, index) => cx.dispatch(Action::CopyAttachment { item, index }),
            Event::FavoriteGif(item, index) => {
                cx.dispatch(Action::FavoriteMessageGif { item, index });
            }
            Event::WantFavorites => cx.dispatch(Action::LoadFavoriteGifs),
            Event::Save(..) | Event::Menu(..) | Event::Forward | Event::Browse | Event::More => {}
        }
        Task::none()
    }

    /// Keeps the size the viewer opened at, once its picture is known, so
    /// the full picture coming doesn't move it. A viewer whose message the
    /// core let go of (a busy channel lets the oldest go) closes, its full
    /// picture with it, and gives the keys back.
    pub fn sync(&mut self, cx: &mut Cx<'_>) -> Task<Message> {
        let state = cx.state();
        let Some(viewer) = state.viewer.as_ref() else {
            self.size = None;
            if self.avatar.is_none() {
                self.zoom = PictureZoom::default();
            }
            return Task::none();
        };
        if !state
            .message(&viewer.item)
            .is_some_and(|message| viewer.showing(message))
        {
            cx.dispatch(Action::CloseImage);
            self.size = None;
            self.zoom = PictureZoom::default();
            cx.request(Request::Focus(Focus::Default));
            return Task::none();
        }
        if self
            .size
            .as_ref()
            .is_some_and(|(item, index, _)| *item == viewer.item && *index == viewer.index)
        {
            return Task::none();
        }
        self.size = None;
        let Some(attachment) = state
            .message(&viewer.item)
            .and_then(|message| message.attachments.get(viewer.index))
        else {
            return Task::none();
        };
        let full = match viewer.pictures.get(&viewer.index) {
            Some(Some(Ok(picture))) => Some((picture.width, picture.height)),
            _ => None,
        };
        if full.is_none() && attachment.dimensions.is_none() && attachment.preview.is_none() {
            return Task::none();
        }
        self.size = Some((
            viewer.item.clone(),
            viewer.index,
            natural_size(full, attachment),
        ));
        Task::none()
    }

    /// The viewer's keys: Escape closes it, the arrows step.
    pub fn key(
        &mut self,
        named: Option<iced::keyboard::key::Named>,
        cx: &mut Cx<'_>,
    ) -> Task<Message> {
        use iced::keyboard::key::Named;
        match named {
            Some(Named::Escape) => self.update(Event::Close, cx),
            Some(Named::ArrowLeft) => self.update(Event::Step(-1), cx),
            Some(Named::ArrowRight) => self.update(Event::Step(1), cx),
            _ => Task::none(),
        }
    }
}

/// Asks where to save a message's attachment, suggesting its own name.
pub fn save(item: String, index: usize, state: &AppState) -> Task<Message> {
    if state.preview {
        return Task::none();
    }
    let name = state
        .message(&item)
        .and_then(|message| message.attachments.get(index))
        .map(|attachment| suggested_name(&attachment.name))
        .unwrap_or_else(|| "attachment".into());
    Task::perform(
        async move {
            rfd::AsyncFileDialog::new()
                .set_title(tr("Save attachment"))
                .set_file_name(name)
                .save_file()
                .await
                .map(|file| file.path().to_owned())
        },
        move |path| Message::Image(Event::Saved(item.clone(), index, path)),
    )
}

/// The picture being viewed, over everything.
pub fn view<'a>(viewed: &'a Viewed, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View {
        s: &viewed.size,
        zoom: viewed.zoom,
        cx,
    }
    .view(viewed)
}

/// The size kept and what the viewer reads, as its parts draw them.
#[derive(Clone, Copy)]
struct View<'a> {
    s: &'a Option<(String, usize, Size)>,
    zoom: PictureZoom,
    cx: Ctx<'a>,
}

/// The places of a message's pictures among its attachments, as the viewer
/// steps through them.
fn pictures_of(state: &AppState, viewer: &yapfast_core::application::Viewer) -> Vec<usize> {
    state
        .message(&viewer.item)
        .into_iter()
        .flat_map(|message| message.attachments.iter().enumerate())
        .filter(|(_, attachment)| attachment.image)
        .map(|(index, _)| index)
        .collect()
}

/// `natural` as large as Discord's viewer shows it in a `window` (its whole
/// height): never enlarged, clear of the bar and what's under it, or between
/// them when that's wider. `several` pictures have buttons at the sides.
fn fitted(window: Size, natural: Size, several: bool) -> Size {
    let fit = |room: Size| {
        let scale = 1f32
            .min(room.width / natural.width.max(1.0))
            .min(room.height / natural.height.max(1.0));
        Size::new(
            (natural.width * scale).round().max(1.0),
            (natural.height * scale).round().max(1.0),
        )
    };
    let beside = if several { 76.0 } else { 24.0 };
    let over = if several { 88.0 } else { 36.0 };
    let clear = fit(Size::new(
        (window.width - 2.0 * beside).max(1.0),
        (window.height - 176.0).max(1.0),
    ));
    let between = fit(Size::new(
        (window.width - 544.0).max(1.0),
        (window.height - 2.0 * over).max(1.0),
    ));
    if clear.width >= between.width {
        clear
    } else {
        between
    }
}

/// What the viewer shows, whatever it's from.
struct Shown<'a> {
    picture: Option<&'a Arc<Picture>>,
    natural: Size,
    kind: crate::layout::AnimationKind,
    detail: crate::privacy::Detail,
    /// Who sent it, at the bar's start.
    author: Option<Element<'a, Message>>,
    /// The bar's buttons after Zoom In.
    buttons: Vec<Element<'a, Message>>,
    /// The message's pictures, when it has several, and the one shown.
    several: Vec<(usize, Option<&'a Arc<Picture>>)>,
    current: usize,
    /// A right press on it.
    menu: Option<Message>,
}

impl<'a> View<'a> {
    /// The picture being viewed, over everything.
    fn view(self, viewed: &'a Viewed) -> Option<Element<'a, Message>> {
        let state = self.cx.state;
        if let Some(file) = &viewed.file {
            let small = self
                .cx
                .uploads
                .thumbnails
                .get(&file.path)
                .and_then(Option::as_ref);
            return Some(self.shown(Shown {
                picture: file.full.as_ref().or(small),
                natural: file.size,
                kind: crate::layout::AnimationKind::Gif,
                detail: crate::privacy::Detail::Messages,
                author: None,
                buttons: Vec::new(),
                several: Vec::new(),
                current: 0,
                menu: None,
            }));
        }
        if let Some(avatar) = &viewed.avatar {
            let full = state.pictures.get(&avatar.url);
            let picture = full.or_else(|| state.pictures.get(&avatar.preview));
            let natural = if avatar.url.ends_with(chat::VIEW_AVATAR) {
                Size::new(chat::VIEW_AVATAR_SIDE as f32, chat::VIEW_AVATAR_SIDE as f32)
            } else {
                picture.map_or(Size::new(128.0, 128.0), |picture| {
                    Size::new(picture.width as f32, picture.height as f32)
                })
            };
            return Some(self.shown(Shown {
                picture,
                natural,
                kind: crate::layout::AnimationKind::Other,
                detail: crate::privacy::Detail::Avatars,
                author: None,
                buttons: Vec::new(),
                several: Vec::new(),
                current: 0,
                menu: None,
            }));
        }
        let viewer = state.viewer.as_ref()?;
        let message = state.message(&viewer.item)?;
        let attachment = message.attachments.get(viewer.index)?;
        let full = match viewer.pictures.get(&viewer.index) {
            Some(Some(Ok(picture))) => Some(picture),
            _ => None,
        };
        let natural = self
            .s
            .as_ref()
            .filter(|(item, index, _)| *item == viewer.item && *index == viewer.index)
            .map(|(_, _, size)| *size)
            .unwrap_or_else(|| {
                natural_size(full.map(|full| (full.width, full.height)), attachment)
            });
        let images = pictures_of(state, viewer);
        let several = if images.len() > 1 {
            images
                .into_iter()
                .map(|index| (index, message.attachments[index].preview.as_ref()))
                .collect()
        } else {
            Vec::new()
        };
        let mut buttons = Vec::new();
        if !state.preview {
            if message.can_forward && crate::forward::allowed(state) {
                buttons.push(self.button(Icon::Forward, tr("Forward"), Event::Forward));
            }
            buttons.push(self.button(
                Icon::Download,
                tr("Save"),
                Event::Save(viewer.item.clone(), viewer.index),
            ));
            if attachment
                .url
                .as_deref()
                .is_some_and(|url| url.starts_with("http"))
            {
                buttons.push(self.button(
                    Icon::Link,
                    tr("Open in Browser"),
                    Event::Browse,
                ));
            }
            buttons.push(self.button(Icon::Ellipsis, tr("More"), Event::More));
        }
        Some(self.shown(Shown {
            picture: full.or(attachment.preview.as_ref()),
            natural,
            kind: if attachment.placement == chat::Placement::Sticker {
                crate::layout::AnimationKind::Sticker
            } else {
                crate::layout::AnimationKind::Gif
            },
            detail: crate::privacy::Detail::Messages,
            author: Some(self.author(message)),
            buttons,
            several,
            current: viewer.index,
            menu: Some(Message::Image(Event::Menu(
                viewer.item.clone(),
                viewer.index,
                false,
            ))),
        }))
    }

    /// The viewer over the window: the dark, the picture in its middle, and
    /// round it what hides while it's zoomed.
    fn shown(self, shown: Shown<'a>) -> Element<'a, Message> {
        let room = self.cx.look.window;
        let window = Size::new(room.width, room.height + BAR);
        let several = !shown.several.is_empty();
        let size = fitted(window, shown.natural, several);
        let place = media_zoom::Room {
            fitted: size,
            room: Size::new(room.width, (room.height - BAR).max(1.0)),
        };
        let viewport = self.zoom.viewport(place);
        let shot = Shot::new(shown.picture, size)
            .animation_kind(shown.kind)
            .fit(Fit::Contain)
            .bare();
        // Fitted, a copy at its size; zoomed, the core's pixels, which
        // the zoom scales as it draws.
        let picture = if self.zoom.active() {
            self.cx.shot_centered(shot, viewport)
        } else {
            self.cx.shot(shot)
        };
        let picture = self.zoom.view(
            picture,
            place,
            |change, room| Message::Image(Event::Zoom(change, room)),
            |start| Message::Image(Event::ZoomSettled(start)),
        );
        let picture = match shown.menu {
            Some(menu) => RightPress::new(picture, move |_| menu.clone()).into(),
            None => picture,
        };
        let picture = crate::widgets::glide::swell_in(
            self.cx.private_shape(shown.detail, picture, 0.0),
            0,
            0.9,
            Duration::from_millis(220),
        );
        let dark = self.cx.look.theme.token_colour("scrim", DARK);
        let backdrop = iced::widget::mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| crate::style::fill(dark)),
        )
        .on_press(Message::Image(Event::Close));
        // In the middle of the window, its title bar counted.
        let middle = container(iced::widget::opaque(picture))
            .center(Length::Fill)
            .padding(Padding::ZERO.bottom(BAR));
        let mut layers = iced::widget::stack![backdrop, middle];
        let zoomed = self.zoom.zoomed();
        let mut bar = row![].spacing(12).height(BUTTON).align_y(Alignment::Center);
        if let Some(author) = shown.author.filter(|_| !zoomed) {
            bar = bar.push(author);
        }
        bar = bar.push(Space::new().width(Length::Fill));
        let mut buttons = vec![if zoomed {
            self.button(
                Icon::ZoomOut,
                tr("Zoom Out"),
                Event::Zoom(media_zoom::Picture::Toggle, place),
            )
        } else {
            self.button(
                Icon::ZoomIn,
                tr("Zoom In"),
                Event::Zoom(media_zoom::Picture::Toggle, place),
            )
        }];
        buttons.extend(shown.buttons);
        bar = bar
            .push(iced::widget::opaque(self.group(buttons)))
            .push(iced::widget::opaque(self.square(
                Icon::XSmall,
                tr("Close"),
                Event::Close,
            )));
        layers = layers.push(
            container(bar)
                .width(Length::Fill)
                .padding(Padding::ZERO.top(36.0 - BAR).left(SIDE).right(SIDE)),
        );
        if several && !zoomed {
            let step = |icon: Icon, label: &'static str, by: isize| {
                iced::widget::opaque(self.square(icon, label, Event::Step(by)))
            };
            layers = layers.push(
                container(
                    row![
                        step(Icon::ArrowLeft, tr("Previous"), -1),
                        Space::new().width(Length::Fill),
                        step(Icon::ArrowRight, tr("Next"), 1),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .padding(Padding::ZERO.left(SIDE).right(SIDE).bottom(BAR)),
            );
            layers = layers.push(self.others(&shown.several, shown.current));
        }
        let shown = crate::widgets::glide::pop_in(
            iced::widget::opaque(layers),
            0,
            iced::Vector::ZERO,
            Duration::from_millis(150),
        );
        crate::theme_art::surface(
            shown,
            self.cx,
            yapfast_core::themes::package::art::ArtSurface::Lightbox,
        )
    }

    /// The message's pictures small along the foot, the others dimmed: as
    /// many as there's room for, round the one shown.
    fn others(
        self,
        pictures: &[(usize, Option<&'a Arc<Picture>>)],
        current: usize,
    ) -> Element<'a, Message> {
        let room = self.cx.look.window.width - 2.0 * 76.0;
        let most = ((room / (SMALL + SMALL_GAP)) as usize).max(1);
        let at = pictures
            .iter()
            .position(|(index, _)| *index == current)
            .unwrap_or(0);
        let from = at
            .saturating_sub(most / 2)
            .min(pictures.len().saturating_sub(most));
        let last = pictures.len() - 1;
        let mut line = row![].spacing(SMALL_GAP);
        for (place, (index, picture)) in pictures.iter().enumerate().skip(from).take(most) {
            let radii = iced::border::Radius {
                top_left: if place == 0 { 8.0 } else { 2.0 },
                bottom_left: if place == 0 { 8.0 } else { 2.0 },
                top_right: if place == last { 8.0 } else { 2.0 },
                bottom_right: if place == last { 8.0 } else { 2.0 },
            };
            let small = self
                .cx
                .shot(Shot::new(*picture, Size::new(SMALL, SMALL)).fit(Fit::Cover).radius(2.0));
            let dim = if *index == current { 0.0 } else { 0.5 };
            let shade = container(Space::new())
                .width(SMALL)
                .height(SMALL)
                .style(move |_| {
                    crate::style::rounded(Color::from_rgba(0.0, 0.0, 0.0, dim), radii)
                });
            line = line.push(
                iced::widget::mouse_area(iced::widget::stack![small, shade])
                    .interaction(iced::mouse::Interaction::Pointer)
                    .on_press(Message::Image(Event::Pick(*index))),
            );
        }
        container(iced::widget::opaque(line))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End)
            .padding(Padding::ZERO.bottom(36.0))
            .into()
    }

    /// Who sent it and when, at the bar's start.
    fn author(self, message: &'a chat::ChatMessage) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let face = self.cx.face(crate::pictures::Face::new(
            message.avatar.as_deref(),
            &message.author,
            BUTTON,
        ));
        let sent = yapfast_core::clock::sent(
            message.timestamp,
            yapfast_core::clock::now_ms() / 1000,
            self.cx.layout.prefs.twelve_hour(),
            self.cx.layout.prefs.clock_seconds,
        );
        let name = crate::message::plain_author(self.cx, message);
        let words = iced::widget::column![
            name,
            text(sent)
                .size(12)
                .line_height(iced::Pixels(16.0))
                .font(theme.font("time", crate::fonts::MEDIUM))
                .color(theme.muted),
        ];
        row![face, words]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
    }

    /// The ground and edge the viewer's buttons lie on.
    fn grounds(self) -> (Color, Color) {
        let theme = self.cx.look.theme;
        (theme.ink(0x2c_2d32, 0x17_181b), theme.border_muted())
    }

    /// One of the bar's buttons: 32 px, its picture 16.
    fn button(self, icon: Icon, label: &'static str, event: Event) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        self.cx
            .look
            .icon_button(icon, label, Message::Image(event))
            .size(32.0, 16)
            .radius(8.0)
            .hover_wash(theme.grey(0x1f, 0x1f))
            .grows(1.001)
            .below()
            .into()
    }

    /// The bar's buttons on one ground.
    fn group(self, buttons: Vec<Element<'a, Message>>) -> Element<'a, Message> {
        let (ground, edge) = self.grounds();
        container(row(buttons).spacing(4))
            .padding(4)
            .height(BUTTON)
            .style(move |_| crate::style::outlined(ground, edge, 12.0))
            .into()
    }

    /// A button of its own: Close, and the two at the sides.
    fn square(self, icon: Icon, label: &'static str, event: Event) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let (ground, edge) = self.grounds();
        container(
            self.cx
                .look
                .icon_button(icon, label, Message::Image(event))
                .size(BUTTON, 20)
                .radius(12.0)
                .hover_wash(theme.grey(0x1f, 0x1f))
                .grows(1.001)
                .below(),
        )
        .style(move |_| crate::style::outlined(ground, edge, 12.0))
        .into()
    }
}

/// The address of the picture being viewed.
pub fn address(state: &AppState) -> Option<String> {
    let viewer = state.viewer.as_ref()?;
    let message = state.message(&viewer.item)?;
    message
        .attachments
        .get(viewer.index)?
        .url
        .as_deref()
        .filter(|url| url.starts_with("http"))
        .map(str::to_owned)
}

/// The bar's More: Copy Image and Copy Link, then what the picture is, each
/// part copied by a click.
pub fn more(app: &mut App) -> Task<Message> {
    let state = app.client.state();
    let Some((item, index, attachment)) = state.viewer.as_ref().and_then(|viewer| {
        let attachment = state.message(&viewer.item)?.attachments.get(viewer.index)?;
        Some((viewer.item.clone(), viewer.index, attachment.clone()))
    }) else {
        return Task::none();
    };
    let key = index.to_string();
    let mut rows =
        vec![MenuRow::new(MenuAct::CopyImage, tr("Copy Image"), Icon::Copy).key(key.clone())];
    if attachment
        .url
        .as_deref()
        .is_some_and(|url| url.starts_with("http"))
    {
        rows.push(MenuRow::new(MenuAct::CopyMediaLink, tr("Copy Link"), Icon::Chain).key(key));
    }
    let at = app.pressed.get();
    app.win.menu = Some(Menu {
        item: Some(item),
        ..Menu::new(iced::Point::new(at.x - 160.0, at.y + 26.0), rows)
    });
    iced::widget::operation::focus(crate::app::NOBODY)
}

/// A message's menu for one of its pictures or videos, at the pointer:
/// in the timeline, its rows and then these; in the viewer or a video
/// full screen, these.
pub(crate) fn media_menu(app: &mut App, item: String, index: usize, video: bool) -> Task<Message> {
    let at = app.pressed.get();
    let preview = app.client.state().preview;
    let link = app
        .client
        .state()
        .message(&item)
        .and_then(|message| message.attachments.get(index))
        .and_then(|attachment| attachment.url.clone())
        .unwrap_or_default();
    let mut rows = media_rows(index, video, preview, !link.is_empty());
    if !video
        && link.starts_with("http")
        && app.layout.extras.on(crate::extras::REVERSE_SEARCH)
    {
        rows.push(crate::extra_acts::search_row(&link));
    }
    // What plugins add to a picture's or a sticker's menu: a picture is named
    // as its attachment (`<message>:<index>`), a sticker by its id.
    #[cfg(feature = "plugins")]
    {
        // The picture as `<message>:<index>`, the message by the id every
        // surface names it with (`d:<id>`), not an own message's row nonce.
        let attachment = app.client.state().message(&item).and_then(|message| {
            Some((
                message.item.clone(),
                message.attachments.get(index)?.clone(),
            ))
        });
        if let Some((message, attachment)) = attachment {
            let sticker = (attachment.placement == yapfast_core::chat::Placement::Sticker)
                .then(|| {
                    attachment.url.as_deref().and_then(|url| {
                        yapfast_plugin_api::event::StickerView::id_of(url).map(str::to_owned)
                    })
                })
                .flatten();
            let added = match sticker {
                Some(id) => crate::plugins_ui::rows_here(
                    app,
                    yapfast_core::plugins::ui::Target::Sticker,
                    &id,
                ),
                None if !video => crate::plugins_ui::rows_here(
                    app,
                    yapfast_core::plugins::ui::Target::Image,
                    &format!("{message}:{index}"),
                ),
                None => Vec::new(),
            };
            rows.extend(added);
        }
    }
    if app.client.state().viewer.is_some() || app.playback.clip_full {
        if rows.is_empty() {
            return Task::none();
        }
        app.win.menu = Some(Menu {
            item: Some(item),
            ..Menu::new(at, rows)
        });
        return iced::widget::operation::focus(crate::app::NOBODY);
    }
    // In the timeline, or the thread beside, the message's own rows
    // come first.
    let Some(row) = crate::timeline::row_of(app, &item) else {
        return Task::none();
    };
    let task = crate::menus::open_menu(app, row, at);
    // A message with no rows of its own still offers the picture's.
    if app.win.menu.is_none() && !rows.is_empty() {
        app.win.menu = Some(Menu {
            item: Some(item),
            ..Menu::new(at, rows)
        });
        return iced::widget::operation::focus(crate::app::NOBODY);
    }
    if let Some(menu) = &mut app.win.menu {
        // A plugin's rows about the picture sit with the picture's own rows
        // (Save, Copy, Open), not at the menu's end with the message's
        // plugins' rows after Copy Message ID: they are about the picture.
        let mut extra = rows.into_iter();
        if let Some(first) = extra.next() {
            // Before Delete and Copy Message ID.
            let at = menu
                .rows
                .iter()
                .position(|row| row.separated)
                .unwrap_or(menu.rows.len());
            let mut inserted = vec![MenuRow {
                separated: true,
                ..first
            }];
            inserted.extend(extra);
            menu.rows.splice(at..at, inserted);
        }
        #[cfg(feature = "plugins")]
        {
            menu.rows = crate::menus::plugin_rows_tidied(std::mem::take(&mut menu.rows));
        }
    }
    task
}

/// What a media row of a menu does to the message `item`'s attachment
/// `index`.
pub fn media_act(app: &mut App, act: MenuAct, item: String, index: usize) -> Task<Message> {
    let link = app
        .client
        .state()
        .message(&item)
        .and_then(|message| message.attachments.get(index))
        .and_then(|attachment| attachment.url.clone())
        .unwrap_or_default();
    let focus = crate::composer::refocus(app);
    match act {
        MenuAct::CopyImage => Task::batch([focus, app.image_event(Event::Copy(item, index))]),
        MenuAct::SaveMedia => Task::batch([focus, save(item, index, app.client.state())]),
        MenuAct::CopyMediaLink => Task::batch([focus, iced::clipboard::write(link.to_string())]),
        MenuAct::OpenMediaLink => {
            crate::browser::open(&link);
            focus
        }
        _ => focus,
    }
}

/// The rows a picture's or video's menu adds: Copy Image (a picture with an
/// address), Save, Copy Link and Open Link (with one), each carrying the
/// attachment's place.
pub fn media_rows(index: usize, video: bool, preview: bool, link: bool) -> Vec<MenuRow> {
    let key = index.to_string();
    let mut rows = Vec::new();
    let row = |act, label, icon| MenuRow::new(act, label, icon).key(key.clone());
    if link && !video && !preview {
        rows.push(row(MenuAct::CopyImage, tr("Copy Image"), Icon::Image));
    }
    if !preview {
        rows.push(row(
            MenuAct::SaveMedia,
            if video {
                tr("Save Video")
            } else {
                tr("Save Image")
            },
            Icon::Download,
        ));
    }
    if link {
        rows.push(row(MenuAct::CopyMediaLink, tr("Copy Link"), Icon::Chain));
        rows.push(row(MenuAct::OpenMediaLink, tr("Open Link"), Icon::Link));
    }
    rows
}

/// A picture's full size where it's known, else the size its full picture
/// is fetched at, else its preview's.
fn natural_size(full: Option<(u32, u32)>, attachment: &Attachment) -> Size {
    let (width, height) = full
        .or_else(|| {
            attachment
                .dimensions
                .map(|(width, height)| fit(width, height))
        })
        .or_else(|| {
            attachment
                .preview
                .as_ref()
                .map(|preview| (preview.width, preview.height))
        })
        .unwrap_or((1, 1));
    Size::new(width.max(1) as f32, height.max(1) as f32)
}

/// The size the core fetches a picture at for viewing: shrunk to fit the
/// core's viewing size.
fn fit(width: u32, height: u32) -> (u32, u32) {
    use yapfast_core::chat::{VIEW_HEIGHT, VIEW_WIDTH};
    let scale = f64::min(
        1.0,
        f64::min(
            f64::from(VIEW_WIDTH) / f64::from(width.max(1)),
            f64::from(VIEW_HEIGHT) / f64::from(height.max(1)),
        ),
    );
    let side = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (side(width), side(height))
}

/// The name a saved file is offered under: the file's own name, without a
/// folder, control or hidden characters, or a leading dot, so a sender
/// can't choose the folder, hide the file or reverse how its extension
/// reads.
pub fn suggested_name(name: &str) -> String {
    let name = Path::new(name)
        .file_name()
        .map(|name| {
            name.to_string_lossy()
                .chars()
                .filter(|&c| !c.is_control() && !links::hidden(c))
                .collect::<String>()
                .trim_start_matches(['.', ' '])
                .to_owned()
        })
        .unwrap_or_default();
    if name.is_empty() {
        "attachment".into()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_files_name_keeps_only_its_own_safe_name() {
        assert_eq!(suggested_name("../../etc/passwd"), "passwd");
        assert_eq!(suggested_name(".hidden"), "hidden");
        assert_eq!(suggested_name("cat\u{202e}gnp.exe"), "catgnp.exe");
        assert_eq!(suggested_name(""), "attachment");
    }

    #[test]
    fn a_picture_menu_offers_what_its_address_allows() {
        let labels = |rows: Vec<MenuRow>| -> Vec<String> {
            rows.into_iter().map(|row| row.label.into_owned()).collect()
        };
        assert_eq!(
            labels(media_rows(0, false, false, true)),
            ["Copy Image", "Save Image", "Copy Link", "Open Link"]
        );
        assert_eq!(
            labels(media_rows(0, true, false, true)),
            ["Save Video", "Copy Link", "Open Link"]
        );
        assert_eq!(labels(media_rows(0, false, false, false)), ["Save Image"]);
        assert_eq!(
            labels(media_rows(0, false, true, true)),
            ["Copy Link", "Open Link"]
        );
    }
}
