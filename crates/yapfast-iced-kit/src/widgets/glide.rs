//! What moves when the window changes under someone: a row's ground
//! fading in ([`tinted`]), a page or a toolbar sliding into place
//! ([`arrive`]), a call's tiles gliding to where they now are
//! ([`glide`]), the ring round whoever talks ([`halo`]). Each asks for the
//! window's redraws only while it moves, and with [`set_moves`] off (Reduce
//! motion) everything is in its place at once.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::{Duration, Instant},
};

use iced::{
    Border, Color, Element, Point, Rectangle, Transformation, Vector,
    advanced::{Renderer as _, Shell, renderer},
    window,
};

use super::{At, Hooks, Inner, Renderer, Wrap};

thread_local! {
    static MOVES: Cell<bool> = const { Cell::new(false) };
    static PLACES: RefCell<HashMap<u64, Moving>> = RefCell::new(HashMap::new());
}

/// Whether things move at all: off until the window says so, and with
/// Reduce motion.
pub fn set_moves(moves: bool) {
    MOVES.set(moves);
    iced::widget::button::set_animated(moves);
}

pub fn moves() -> bool {
    MOVES.get()
}

/// How far along something that began at `started` is, eased out: quick
/// off the mark, slow to settle.
fn eased(started: Instant, duration: Duration, now: Instant) -> f32 {
    let t = now.saturating_duration_since(started).as_secs_f32() / duration.as_secs_f32();
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// `amount` of the way from one colour to another, see-through ones too.
pub fn mix(from: Color, to: Color, amount: f32) -> Color {
    let between = |a: f32, b: f32| a + (b - a) * amount;
    let a = between(from.a, to.a);
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    Color {
        r: between(from.r * from.a, to.r * to.a) / a,
        g: between(from.g * from.a, to.g * to.a) / a,
        b: between(from.b * from.a, to.b * to.a) / a,
        a,
    }
}

/// Draws `draw` `by` as opaque as it would be, where the renderer can.
pub fn faded<R>(by: f32, draw: impl FnOnce() -> R) -> R {
    iced_tiny_skia::with_opacity(by, draw)
}

/// How far something that comes and goes shows, from 0 to 1.
#[derive(Default)]
pub struct Presence {
    on: bool,
    shown: f32,
    since: Option<(Instant, f32)>,
}

impl Presence {
    /// Has it come or go from `now`; true when that changed.
    pub fn set(&mut self, on: bool, now: Instant) -> bool {
        let changed = self.on != on;
        if changed {
            self.on = on;
            self.since = Some((now, self.shown));
        }
        changed
    }

    /// Moves it on to `now`, coming over `rise` and going over `fall`; true
    /// while it still moves.
    pub fn frame(&mut self, now: Instant, rise: Duration, fall: Duration) -> bool {
        let to = f32::from(self.on);
        let lasts = if self.on { rise } else { fall };
        match self.since {
            Some((since, from))
                if moves() && now.saturating_duration_since(since) < lasts =>
            {
                self.shown = from + (to - from) * eased(since, lasts, now);
                true
            }
            _ => {
                self.shown = to;
                self.since = None;
                false
            }
        }
    }

    pub fn shown(&self) -> f32 {
        self.shown
    }

    /// Whether it's to be there, however far it has come.
    pub fn wanted(&self) -> bool {
        self.on
    }
}

// ---------------------------------------------------------------------------
// A ground that fades from one colour to the next

/// Time for a ground to light up, and to go back.
const LIGHT: Duration = Duration::from_millis(90);
const DIM: Duration = Duration::from_millis(180);

/// `child` on `ground`, which fades from the colour it had as it changes.
pub fn tinted<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    ground: Color,
    border: Border,
    shadow: iced::Shadow,
) -> Element<'a, M> {
    tinted_short(child, ground, border, shadow, 0.0)
}

/// [`tinted`], the ground ending `short` of the child's right edge.
pub fn tinted_short<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    ground: Color,
    border: Border,
    shadow: iced::Shadow,
    short: f32,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Tinted {
            ground,
            border,
            shadow,
            short,
        },
    )
    .into()
}

struct Tinted {
    ground: Color,
    border: Border,
    shadow: iced::Shadow,
    short: f32,
}

#[derive(Default)]
struct TintState {
    from: Color,
    to: Option<Color>,
    started: Option<Instant>,
}

impl TintState {
    fn lasts(&self) -> Duration {
        if self.to.is_some_and(|to| to.a < self.from.a) {
            DIM
        } else {
            LIGHT
        }
    }

    fn shown(&self, now: Instant) -> Color {
        let to = self.to.unwrap_or(Color::TRANSPARENT);
        match self.started {
            Some(started) => mix(self.from, to, eased(started, self.lasts(), now)),
            None => to,
        }
    }
}

impl<M> Hooks<M> for Tinted {
    type State = TintState;

    fn diff(&self, state: &mut TintState) {
        if state.to != Some(self.ground) {
            let now = Instant::now();
            state.from = state.shown(now);
            state.started = state.to.filter(|_| moves()).map(|_| now);
            state.to = Some(self.ground);
        }
    }

    fn update(
        &mut self,
        state: &mut TintState,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        <Self as Hooks<M>>::diff(self, state);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(started) = state.started
        {
            if now.saturating_duration_since(started) < state.lasts() {
                shell.request_redraw();
            } else {
                state.started = None;
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &TintState,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let ground = if state.started.is_some() {
            state.shown(Instant::now())
        } else {
            self.ground
        };
        if ground.a > 0.0 || self.border.width > 0.0 || self.shadow.color.a > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        width: (at.bounds.width - self.short).max(0.0),
                        ..at.bounds
                    },
                    border: self.border,
                    shadow: self.shadow,
                    ..Default::default()
                },
                ground,
            );
        }
        child(renderer);
    }
}

// ---------------------------------------------------------------------------
// What answers the pointer

/// How long a button's picture takes to grow or go back, eased as
/// `cubic-bezier(.16, 1, .3, 1)`.
const GROWS: Duration = Duration::from_millis(400);

/// `child` growing to `by` its size while the pointer is on it and holds
/// nothing down, as the pictures of Discord's hover bar do.
pub fn grown<'a, M: 'a>(child: impl Into<Element<'a, M>>, by: f32) -> Element<'a, M> {
    Wrap::new(child, Grown { by }).into()
}

struct Grown {
    by: f32,
}

#[derive(Default)]
struct GrownState {
    held: bool,
    on: bool,
    from: f32,
    started: Option<Instant>,
}

impl GrownState {
    fn shown(&self, now: Instant) -> f32 {
        let to = f32::from(self.on);
        match self.started {
            Some(started) => {
                let t = now.saturating_duration_since(started).as_secs_f32() / GROWS.as_secs_f32();
                let along = crate::theme::cubic(0.16, 1.0, 0.3, 1.0, t.clamp(0.0, 1.0));
                self.from + (to - self.from) * along
            }
            None => to,
        }
    }
}

impl<M> Hooks<M> for Grown {
    type State = GrownState;

    fn update(
        &mut self,
        state: &mut GrownState,
        event: &iced::Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        use iced::mouse::{Button, Event};
        match event {
            iced::Event::Mouse(Event::ButtonPressed(Button::Left)) => {
                state.held = at.cursor.is_over(at.bounds);
            }
            iced::Event::Mouse(Event::ButtonReleased(Button::Left)) => state.held = false,
            _ => {}
        }
        let on = !state.held && at.cursor.is_over(at.bounds);
        if on != state.on {
            let now = Instant::now();
            state.from = state.shown(now);
            state.on = on;
            state.started = moves().then_some(now);
            shell.request_redraw();
        }
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(started) = state.started
        {
            if now.saturating_duration_since(started) < GROWS {
                shell.request_redraw();
            } else {
                state.started = None;
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &GrownState,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let by = 1.0 + (self.by - 1.0) * state.shown(Instant::now());
        if (by - 1.0).abs() < 0.001 {
            child(renderer);
            return;
        }
        let centre = at.bounds.center();
        let grown = Transformation::translate(centre.x, centre.y)
            * Transformation::scale(by)
            * Transformation::translate(-centre.x, -centre.y);
        renderer.with_transformation(grown, child);
    }
}

/// `child` on a `ground` of `radius` with an edge and a shadow of its own at
/// rest, and others while the pointer is on it.
pub fn lifted<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    ground: Color,
    radius: f32,
    rest: (Color, iced::Shadow),
    lit: (Color, iced::Shadow),
) -> Element<'a, M> {
    Wrap::new(
        child,
        Lifted {
            ground,
            radius,
            rest,
            lit,
        },
    )
    .into()
}

struct Lifted {
    ground: Color,
    radius: f32,
    rest: (Color, iced::Shadow),
    lit: (Color, iced::Shadow),
}

impl<M> Hooks<M> for Lifted {
    type State = bool;

    fn update(
        &mut self,
        on: &mut bool,
        _event: &iced::Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        let over = at.cursor.is_over(at.bounds);
        if over != *on {
            *on = over;
            shell.request_redraw();
        }
        child.update(shell);
    }

    fn draw(
        &self,
        on: &bool,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let (edge, shadow) = if *on { self.lit } else { self.rest };
        renderer.fill_quad(
            renderer::Quad {
                bounds: at.bounds,
                border: Border {
                    color: edge,
                    width: 1.0,
                    radius: self.radius.into(),
                },
                shadow,
                ..Default::default()
            },
            self.ground,
        );
        child(renderer);
    }
}

// ---------------------------------------------------------------------------
// Something new sliding in

/// `child` sliding in from `from` as it fades in, over `duration`, when it
/// first shows and whenever `key` changes.
pub fn arrive<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    key: u64,
    from: Vector,
    duration: Duration,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Arrive {
            key,
            from,
            duration,
            clip: true,
            scale: 1.0,
        },
    )
    .into()
}

/// [`arrive`] for something small that floats over the rest, a toolbar:
/// not cut to its bounds, as its shadow lies outside them.
pub fn pop_in<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    key: u64,
    from: Vector,
    duration: Duration,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Arrive {
            key,
            from,
            duration,
            clip: false,
            scale: 1.0,
        },
    )
    .into()
}

/// `child` growing to its size from `scale` of it as it fades in, over
/// `duration`, when it first shows and whenever `key` changes.
pub fn swell_in<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    key: u64,
    scale: f32,
    duration: Duration,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Arrive {
            key,
            from: Vector::ZERO,
            duration,
            clip: false,
            scale,
        },
    )
    .into()
}

/// `child` cut to its own bounds: what it draws past them doesn't show.
pub fn cut<'a, M: 'a>(child: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Wrap::new(child, Cut).into()
}

struct Cut;

impl<M> Hooks<M> for Cut {
    type State = super::Stateless;

    fn draw(
        &self,
        _: &Self::State,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        renderer.with_layer(at.bounds, |renderer| child(renderer));
    }
}

/// A key for [`arrive`] and [`glide`] out of anything that names what shows.
pub fn key(of: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

struct Arrive {
    key: u64,
    from: Vector,
    duration: Duration,
    /// Whether it's cut to its own bounds on its way in, so a page doesn't
    /// slide over what's beside it.
    clip: bool,
    /// How large it starts, of its size.
    scale: f32,
}

#[derive(Default)]
struct ArriveState {
    key: Option<u64>,
    started: Option<Instant>,
}

impl<M> Hooks<M> for Arrive {
    type State = ArriveState;

    fn diff(&self, state: &mut ArriveState) {
        if state.key != Some(self.key) {
            state.key = Some(self.key);
            state.started = moves().then(Instant::now);
        }
    }

    fn update(
        &mut self,
        state: &mut ArriveState,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        <Self as Hooks<M>>::diff(self, state);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(started) = state.started
        {
            if now.saturating_duration_since(started) < self.duration {
                shell.request_redraw();
            } else {
                state.started = None;
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &ArriveState,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let Some(started) = state.started else {
            child(renderer);
            return;
        };
        let shown = eased(started, self.duration, Instant::now());
        let away = self.from * (1.0 - shown);
        let mut away = Transformation::translate(away.x, away.y);
        if self.scale != 1.0 {
            let (centre, scale) = (at.bounds.center(), self.scale + (1.0 - self.scale) * shown);
            away = away
                * Transformation::translate(centre.x, centre.y)
                * Transformation::scale(scale)
                * Transformation::translate(-centre.x, -centre.y);
        }
        faded(shown, || {
            if self.clip {
                renderer.with_layer(at.bounds, |renderer| {
                    renderer.with_transformation(away, child);
                });
            } else {
                renderer.with_transformation(away, child);
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Things that change places

/// How long a tile takes to reach its new place.
const GLIDE: Duration = Duration::from_millis(260);
/// How large something new starts from.
const NEW: f32 = 0.86;

/// Where something is, was, and when it set off.
struct Moving {
    arrangement: u64,
    at: Rectangle,
    from: Rectangle,
    fresh: bool,
    started: Option<Instant>,
}

impl Moving {
    fn shown(&self, now: Instant) -> Rectangle {
        let Some(started) = self.started else {
            return self.at;
        };
        let amount = eased(started, GLIDE, now);
        let between = |a: f32, b: f32| a + (b - a) * amount;
        Rectangle {
            x: between(self.from.x, self.at.x),
            y: between(self.from.y, self.at.y),
            width: between(self.from.width, self.at.width),
            height: between(self.from.height, self.at.height),
        }
    }
}

/// Forgets the places of all but `keys`: what left comes back as new.
pub fn keep_places(keys: &[u64]) {
    PLACES.with_borrow_mut(|places| places.retain(|key, _| keys.contains(key)));
}

/// `child`, gliding from where it last was to where it's now laid out when
/// `arrangement` changes, and growing in when it's new. Moved or resized in
/// the same arrangement (the window's edge dragged), it's there at once.
pub fn glide<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    key: u64,
    arrangement: u64,
) -> Element<'a, M> {
    Wrap::new(child, Glide { key, arrangement }).into()
}

struct Glide {
    key: u64,
    arrangement: u64,
}

fn smaller(of: Rectangle, by: f32) -> Rectangle {
    let centre = of.center();
    let (width, height) = (of.width * by, of.height * by);
    Rectangle::new(
        Point::new(centre.x - width / 2.0, centre.y - height / 2.0),
        iced::Size::new(width, height),
    )
}

/// Notes where `key` is at `now`, and says whether it still moves.
fn settle(key: u64, arrangement: u64, at: Rectangle, now: Instant) -> bool {
    PLACES.with_borrow_mut(|places| {
        let Some(place) = places.get_mut(&key) else {
            places.insert(
                key,
                Moving {
                    arrangement,
                    at,
                    from: smaller(at, NEW),
                    fresh: true,
                    started: moves().then_some(now),
                },
            );
            return moves();
        };
        if place.arrangement != arrangement {
            place.arrangement = arrangement;
            if place.at != at {
                place.from = place.shown(now);
                place.fresh = false;
                place.started = moves().then_some(now);
            }
        }
        place.at = at;
        if place
            .started
            .is_some_and(|started| now.saturating_duration_since(started) >= GLIDE)
        {
            place.started = None;
        }
        place.started.is_some()
    })
}

impl<M> Hooks<M> for Glide {
    type State = super::Stateless;

    fn update(
        &mut self,
        _state: &mut Self::State,
        event: &iced::Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && settle(self.key, self.arrangement, at.bounds, *now)
        {
            shell.request_redraw();
        }
        child.update(shell);
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let now = Instant::now();
        let moving = PLACES.with_borrow(|places| {
            places.get(&self.key).and_then(|place| {
                let started = place.started?;
                let opacity = if place.fresh {
                    eased(started, GLIDE, now)
                } else {
                    1.0
                };
                Some((place.shown(now), opacity))
            })
        });
        let (Some((shown, opacity)), true) = (moving, at.bounds.width > 0.0) else {
            child(renderer);
            return;
        };
        let (to, here) = (shown.center(), at.bounds.center());
        faded(opacity, || {
            renderer.with_transformation(
                Transformation::translate(to.x, to.y)
                    * Transformation::scale(shown.width / at.bounds.width)
                    * Transformation::translate(-here.x, -here.y),
                child,
            );
        });
    }
}

// ---------------------------------------------------------------------------
// What comes and goes over something that stays

/// Time for what lies over a call to come, and to go.
const SHOW: Duration = Duration::from_millis(200);

/// `child` while `on`: it fades in, and out again, moving from and to `away`
/// from its place. Gone, it takes no clicks.
pub fn fading<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    on: bool,
    away: Vector,
) -> Element<'a, M> {
    Wrap::new(child, Fading { on, away }).into()
}

struct Fading {
    on: bool,
    away: Vector,
}

impl<M> Hooks<M> for Fading {
    type State = Presence;

    fn diff(&self, state: &mut Presence) {
        state.set(self.on, Instant::now());
    }

    fn update(
        &mut self,
        state: &mut Presence,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        if state.set(self.on, Instant::now()) {
            shell.request_redraw();
        }
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && state.frame(*now, SHOW, SHOW)
        {
            shell.request_redraw();
        }
        if self.on {
            child.update(shell);
        }
    }

    fn interaction(
        &self,
        _state: &Presence,
        _at: At,
        child: iced::mouse::Interaction,
    ) -> iced::mouse::Interaction {
        if self.on {
            child
        } else {
            iced::mouse::Interaction::None
        }
    }

    fn overlays(&self) -> bool {
        self.on
    }

    fn draw(
        &self,
        state: &Presence,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let shown = if moves() {
            state.shown()
        } else {
            f32::from(self.on)
        };
        if shown <= 0.0 {
            return;
        }
        let away = self.away * (1.0 - shown);
        faded(shown, || {
            renderer.with_layer(at.bounds, |renderer| {
                renderer.with_transformation(
                    Transformation::translate(away.x.round(), away.y.round()),
                    |renderer| child(renderer),
                );
            });
        });
    }
}

// ---------------------------------------------------------------------------
// The ring round whoever talks

/// Time for the ring to light up, and to go out: slower, so it doesn't
/// flicker between words.
const RING_IN: Duration = Duration::from_millis(90);
const RING_OUT: Duration = Duration::from_millis(280);

/// Over `child`, a ring in `color` with a soft glow inside it, fading in
/// and out as `color` comes and goes.
pub fn halo<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    color: Option<Color>,
    width: f32,
    radius: f32,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Halo {
            color,
            width,
            radius,
            edge: None,
        },
    )
    .into()
}

/// [`halo`] as Discord's: a plain ring with a line of `edge` inside it.
pub fn ring<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    color: Option<Color>,
    edge: Color,
    width: f32,
    radius: f32,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Halo {
            color,
            width,
            radius,
            edge: Some(edge),
        },
    )
    .into()
}

struct Halo {
    color: Option<Color>,
    width: f32,
    radius: f32,
    edge: Option<Color>,
}

#[derive(Default)]
struct HaloState {
    ink: Color,
    on: bool,
    from: f32,
    started: Option<Instant>,
}

impl HaloState {
    fn lasts(&self) -> Duration {
        if self.on { RING_IN } else { RING_OUT }
    }

    fn shown(&self, now: Instant) -> f32 {
        let to = f32::from(self.on);
        match self.started {
            Some(started) => self.from + (to - self.from) * eased(started, self.lasts(), now),
            None => to,
        }
    }
}

impl<M> Hooks<M> for Halo {
    type State = HaloState;

    fn diff(&self, state: &mut HaloState) {
        if let Some(color) = self.color {
            state.ink = color;
        }
        if state.on != self.color.is_some() {
            let now = Instant::now();
            state.from = state.shown(now);
            state.on = self.color.is_some();
            state.started = moves().then_some(now);
        }
    }

    fn update(
        &mut self,
        state: &mut HaloState,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        <Self as Hooks<M>>::diff(self, state);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(started) = state.started
        {
            if now.saturating_duration_since(started) < state.lasts() {
                shell.request_redraw();
            } else {
                state.started = None;
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &HaloState,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        child(renderer);
        let shown = state.shown(Instant::now());
        if shown <= 0.0 {
            return;
        }
        let mut ring = |inset: f32, width: f32, ink: Color| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: at.bounds.shrink(inset),
                    border: Border {
                        color: ink.scale_alpha(shown),
                        width,
                        radius: (self.radius - inset).max(0.0).into(),
                    },
                    ..Default::default()
                },
                Color::TRANSPARENT,
            );
        };
        ring(0.0, self.width, state.ink);
        if let Some(edge) = self.edge {
            ring(self.width, 1.0, edge);
            return;
        }
        ring(self.width, 2.0, state.ink.scale_alpha(0.32));
        ring(self.width + 2.0, 2.0, state.ink.scale_alpha(0.14));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, width: f32) -> Rectangle {
        Rectangle::new(Point::new(x, 0.0), iced::Size::new(width, 50.0))
    }

    #[test]
    fn a_tile_glides_only_when_the_arrangement_changes() {
        set_moves(true);
        let start = Instant::now();
        assert!(settle(1, 1, at(0.0, 100.0), start), "new, it grows in");
        assert!(!settle(1, 1, at(0.0, 100.0), start + GLIDE));
        assert!(
            !settle(1, 1, at(40.0, 90.0), start + GLIDE),
            "the window resized: there at once"
        );
        let moved = start + GLIDE * 2;
        assert!(settle(1, 2, at(200.0, 50.0), moved));
        PLACES.with_borrow(|places| {
            let place = &places[&1];
            assert_eq!(place.shown(moved), at(40.0, 90.0), "from where it was");
            assert_eq!(place.shown(moved + GLIDE), at(200.0, 50.0));
        });
        assert!(!settle(1, 2, at(200.0, 50.0), moved + GLIDE), "then it rests");
        keep_places(&[]);
        assert!(PLACES.with_borrow(HashMap::is_empty));
        set_moves(false);
        assert!(!settle(1, 3, at(0.0, 100.0), moved), "nothing moves");
        keep_places(&[]);
    }

    #[test]
    fn a_ground_fades_and_rests() {
        set_moves(true);
        let mut state = TintState::default();
        let tint = |ground| Tinted {
            ground,
            border: Border::default(),
            shadow: iced::Shadow::default(),
            short: 0.0,
        };
        <_ as Hooks<()>>::diff(&tint(Color::TRANSPARENT), &mut state);
        assert!(state.started.is_none(), "it doesn't fade in as it's built");
        <_ as Hooks<()>>::diff(&tint(Color::WHITE), &mut state);
        let started = state.started.expect("it sets off");
        assert_eq!(state.shown(started).a, 0.0);
        assert_eq!(state.shown(started + LIGHT), Color::WHITE);
        set_moves(false);
        <_ as Hooks<()>>::diff(&tint(Color::BLACK), &mut state);
        assert!(state.started.is_none());
    }
}
