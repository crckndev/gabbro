//! Discord's spinner: two squares that wander round the corners of a 32 px
//! box, turning and shrinking on the way.

use std::time::{Duration, Instant};

use iced::{
    Color, Element, Length, Rectangle, Size, Theme,
    advanced::{
        Clipboard, Layout, Shell, Widget, image::Handle, layout, mouse, renderer, widget::Tree,
    },
    window,
};

use super::Renderer;

/// The box, a square, and how far it goes along each side.
const BOX: f32 = 32.0;
const SIDE: f32 = 10.0;
const FAR: f32 = 22.0;
/// Once round, and how far ahead the second square is.
const ROUND: Duration = Duration::from_millis(1800);
const AHEAD: Duration = Duration::from_millis(900);
/// Between frames: it's drawn on the CPU, and turns as smoothly at 60.
const FRAME: Duration = Duration::from_millis(16);

/// The spinner, in `ink`.
pub struct Cubes {
    square: Handle,
    since: Instant,
}

/// The spinner, going since `since`, so one drawn again goes on.
pub fn cubes(ink: Color, since: Instant) -> Cubes {
    let mut pixels = ink.into_rgba8().repeat(16 * 16);
    crate::canvas::to_native(&mut pixels);
    Cubes {
        square: Handle::from_rgba(16, 16, pixels),
        since,
    }
}

/// Where a square is `at` of the way round: how far right and down, its turn
/// in degrees and its scale. Each quarter eases in and out by itself.
fn place(at: f32) -> (f32, f32, f32, f32) {
    let quarter = (at * 4.0).floor().min(3.0);
    let t = at * 4.0 - quarter;
    // ease-in-out, near enough
    let t = t * t * (3.0 - 2.0 * t);
    let mix = |from: f32, to: f32| from + (to - from) * t;
    let turn = -90.0 * (quarter + t);
    match quarter as u8 {
        0 => (mix(0.0, FAR), 0.0, turn, mix(1.0, 0.5)),
        1 => (FAR, mix(0.0, FAR), turn, mix(0.5, 1.0)),
        2 => (mix(FAR, 0.0), FAR, turn, mix(1.0, 0.5)),
        _ => (0.0, mix(FAR, 0.0), turn, mix(0.5, 1.0)),
    }
}

impl<M> Widget<M, Theme, Renderer> for Cubes {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(BOX), Length::Fixed(BOX))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(BOX, BOX))
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &iced::Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && super::glide::moves()
        {
            shell.request_redraw_at(window::RedrawRequest::At(*now + FRAME));
        }
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::image::Renderer as _;
        let bounds = layout.bounds();
        let gone = if super::glide::moves() {
            self.since.elapsed()
        } else {
            Duration::ZERO
        };
        for ahead in [Duration::ZERO, AHEAD] {
            let at = ((gone + ahead).as_secs_f32() / ROUND.as_secs_f32()).fract();
            let (right, down, turn, scale) = place(at);
            let side = SIDE * scale;
            renderer.draw_image(
                iced::advanced::image::Image {
                    handle: self.square.clone(),
                    filter_method: iced::advanced::image::FilterMethod::Linear,
                    rotation: iced::Radians(turn.to_radians()),
                    border_radius: Default::default(),
                    opacity: 1.0,
                    snap: false,
                },
                Rectangle {
                    x: bounds.x + right + (SIDE - side) / 2.0,
                    y: bounds.y + down + (SIDE - side) / 2.0,
                    width: side,
                    height: side,
                },
                *viewport,
            );
        }
    }
}

impl<'a, M: 'a> From<Cubes> for Element<'a, M> {
    fn from(cubes: Cubes) -> Self {
        Element::new(cubes)
    }
}

#[test]
fn a_square_goes_round_the_box_and_comes_back() {
    let near = |(x, y, turn, scale): (f32, f32, f32, f32), to: (f32, f32, f32, f32)| {
        for (a, b) in [(x, to.0), (y, to.1), (turn, to.2), (scale, to.3)] {
            assert!((a - b).abs() < 0.01, "{a} is not {b}");
        }
    };
    near(place(0.0), (0.0, 0.0, 0.0, 1.0));
    near(place(0.25), (FAR, 0.0, -90.0, 0.5));
    near(place(0.5), (FAR, FAR, -180.0, 1.0));
    near(place(0.75), (0.0, FAR, -270.0, 0.5));
    near(place(0.99999), (0.0, 0.0, -360.0, 1.0));
}
