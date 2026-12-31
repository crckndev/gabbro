//! The grid of a link preview or a bot's card, as Discord's client lays it
//! out: words at the left with a small picture beside them, then what
//! spans both, all as wide as the widest of it would like to be. And the
//! grid of a card's fields, whose columns are twelve that share the room
//! as a browser's `auto` columns do.
//!
//! iced's own row and column can't say either: a column that shrinks gives
//! what fills it only as much as its other parts take, and columns whose
//! width comes from several rows need all of them measured first.

use iced::{
    Element, Length, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, renderer,
        widget::{Operation, Tree},
    },
};

use super::Renderer;

/// The room between a card's words and the picture beside them.
const BESIDE: f32 = 16.0;
/// A fields grid's columns, and the room between them and between rows.
const COLUMNS: usize = 12;
const GAP: f32 = 8.0;

enum Plan {
    Card {
        /// How many of the parts are words, which come first.
        words: usize,
        /// The room over each part.
        over: Vec<f32>,
        picture: bool,
        cap: f32,
        whole: bool,
    },
    /// Each field's row, its first column and how many it takes; and how
    /// wide each would like to be, once asked.
    Fields {
        places: Vec<(usize, usize, usize)>,
        natural: Vec<f32>,
    },
    /// Parts under one another, each with the room over it, as wide as the
    /// widest when asked and as the room there is when not.
    Stack(Vec<f32>),
    /// Takes its part's width and no height, and shows nothing.
    Strut,
}

/// Parts laid out by one of the plans above.
pub struct Card<'a, M> {
    parts: Vec<Element<'a, M>>,
    plan: Plan,
}

/// A card's parts: `words` under one another, each with the room over it,
/// `picture` at their right and `below` under both. It's as wide as what's
/// in it, at most `cap`; or that wide whatever is in it, when `whole`.
pub fn card<'a, M>(
    words: Vec<(f32, Element<'a, M>)>,
    picture: Option<Element<'a, M>>,
    below: Vec<(f32, Element<'a, M>)>,
    cap: f32,
    whole: bool,
) -> Card<'a, M> {
    let count = words.len();
    let has_picture = picture.is_some();
    let (over, parts) = words
        .into_iter()
        .chain(picture.map(|picture| (GAP, picture)))
        .chain(below)
        .unzip();
    Card {
        parts,
        plan: Plan::Card {
            words: count,
            over,
            picture: has_picture,
            cap,
            whole,
        },
    }
}

/// A card's fields, each with whether it may share its row: those that may
/// sit up to three to a row.
pub fn fields<'a, M>(fields: impl IntoIterator<Item = (Element<'a, M>, bool)>) -> Card<'a, M> {
    let (parts, inline): (Vec<_>, Vec<_>) = fields.into_iter().unzip();
    let places = places(&inline);
    Card {
        parts,
        plan: Plan::Fields {
            places,
            natural: Vec::new(),
        },
    }
}

/// `parts` under one another, each with the room over it: a field's name and
/// value.
pub fn stack<'a, M>(parts: Vec<(f32, Element<'a, M>)>) -> Card<'a, M> {
    let (over, parts) = parts.into_iter().unzip();
    Card {
        parts,
        plan: Plan::Stack(over),
    }
}

/// `part`'s width with none of its height, for a column that shrinks to be
/// at least as wide as something that fills it.
pub fn strut<'a, M>(part: impl Into<Element<'a, M>>) -> Card<'a, M> {
    Card {
        parts: vec![part.into()],
        plan: Plan::Strut,
    }
}

/// Where each field goes: its row, first column and columns.
fn places(inline: &[bool]) -> Vec<(usize, usize, usize)> {
    let mut rows: Vec<usize> = Vec::new();
    let mut open = false;
    for &inline in inline {
        if inline && open && rows.last().is_some_and(|count| *count < 3) {
            *rows.last_mut().expect("a row") += 1;
        } else {
            rows.push(1);
        }
        open = inline;
    }
    rows.iter()
        .enumerate()
        .flat_map(|(row, &count)| {
            let span = COLUMNS / count;
            (0..count).map(move |at| (row, at * span, span))
        })
        .collect()
}

/// How wide each column would like to be, for fields that would like to be
/// `natural` wide: those over fewer columns are asked first, and each adds
/// what its columns lack, evenly.
fn wishes(places: &[(usize, usize, usize)], natural: &[f32]) -> [f32; COLUMNS] {
    let mut wish = [0.0_f32; COLUMNS];
    for span in [4, 6, 12] {
        let mut more = [0.0_f32; COLUMNS];
        for (&(_, start, columns), &natural) in places.iter().zip(natural) {
            if columns != span {
                continue;
            }
            let own = start..start + span;
            let has = wish[own.clone()].iter().sum::<f32>() + GAP * (span - 1) as f32;
            let lacks = ((natural - has) / span as f32).max(0.0);
            for more in &mut more[own] {
                *more = more.max(lacks);
            }
        }
        for (wish, more) in wish.iter_mut().zip(more) {
            *wish += more;
        }
    }
    wish
}

/// The columns in `room`: each grows evenly to what it would like, and what
/// is left goes to all of them.
fn columns(wish: [f32; COLUMNS], room: f32) -> [f32; COLUMNS] {
    let mut free = (room - GAP * (COLUMNS - 1) as f32).max(0.0);
    let mut width = [0.0_f32; COLUMNS];
    let mut growing: Vec<usize> = (0..COLUMNS).filter(|&at| wish[at] > 0.0).collect();
    while !growing.is_empty() && free > 0.01 {
        let share = free / growing.len() as f32;
        let step = growing
            .iter()
            .map(|&at| wish[at] - width[at])
            .fold(share, f32::min);
        for &at in &growing {
            width[at] += step;
        }
        free -= step * growing.len() as f32;
        growing.retain(|&at| wish[at] - width[at] > 0.01);
    }
    let rest = free.max(0.0) / COLUMNS as f32;
    width.map(|width| width + rest)
}

fn asks(width: f32) -> layout::Limits {
    layout::Limits::with_compression(
        Size::ZERO,
        Size::new(width.max(0.0), f32::INFINITY),
        Size::new(true, false),
    )
}

fn gives(width: f32) -> layout::Limits {
    layout::Limits::new(Size::ZERO, Size::new(width.max(0.0), f32::INFINITY))
}

/// `room`, or what a part would like when rounding took less than a pixel
/// from it: its words mustn't wrap for that.
fn at_least(room: f32, natural: f32) -> f32 {
    if natural <= room + 1.0 {
        room.max(natural)
    } else {
        room
    }
}

impl<M> Card<'_, M> {
    fn natural(&mut self, tree: &mut Tree, renderer: &Renderer, at: usize, room: f32) -> Size {
        self.parts[at]
            .as_widget_mut()
            .layout(&mut tree.children[at], renderer, &asks(room))
            .size()
    }

    fn lay(&mut self, tree: &mut Tree, renderer: &Renderer, at: usize, room: f32) -> layout::Node {
        self.parts[at]
            .as_widget_mut()
            .layout(&mut tree.children[at], renderer, &gives(room))
    }
}

impl<M> Widget<M, Theme, Renderer> for Card<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max = limits.max().width;
        let count = self.parts.len();
        match &mut self.plan {
            Plan::Strut => {
                let width = self.natural(tree, renderer, 0, max).width;
                let part = self.lay(tree, renderer, 0, max);
                layout::Node::with_children(Size::new(width.min(max), 0.0), vec![part])
            }
            Plan::Stack(over) => {
                let over = std::mem::take(over);
                let asked = limits.compression().width;
                let (mut width, mut y) = (0.0_f32, 0.0);
                let mut nodes = Vec::with_capacity(count);
                for (at, over) in over.iter().enumerate() {
                    let node = if asked {
                        self.parts[at].as_widget_mut().layout(
                            &mut tree.children[at],
                            renderer,
                            &asks(max),
                        )
                    } else {
                        self.lay(tree, renderer, at, max)
                    };
                    let size = node.size();
                    width = width.max(size.width);
                    nodes.push(node.move_to(Point::new(0.0, y + over)));
                    y += over + size.height;
                }
                self.plan = Plan::Stack(over);
                layout::Node::with_children(Size::new(width, y), nodes)
            }
            Plan::Card {
                words,
                over,
                picture,
                cap,
                whole,
            } => {
                let (words, over) = (*words, std::mem::take(over));
                let (picture, max, whole) = (picture.then_some(words), max.min(*cap), *whole);
                let shown = picture.map(|at| self.lay(tree, renderer, at, max));
                let beside = shown
                    .as_ref()
                    .map_or(0.0, |shown| shown.size().width + BESIDE);
                let first_below = words + usize::from(shown.is_some());
                let mut natural = vec![0.0; count];
                let mut width = 0.0_f32;
                for (at, own) in natural.iter_mut().enumerate().take(words) {
                    *own = self.natural(tree, renderer, at, max - beside).width;
                    width = width.max(*own + beside);
                }
                for (at, own) in natural.iter_mut().enumerate().skip(first_below) {
                    *own = self.natural(tree, renderer, at, max).width;
                    width = width.max(*own);
                }
                let width = if whole { max } else { width.min(max).round() };
                let mut nodes = Vec::with_capacity(count);
                let mut y = 0.0;
                for at in 0..words {
                    let room = at_least(width - beside, natural[at]);
                    let node = self.lay(tree, renderer, at, room);
                    y += over[at];
                    let height = node.size().height;
                    nodes.push(node.move_to(Point::new(0.0, y)));
                    y += height;
                }
                if let Some(shown) = shown {
                    let size = shown.size();
                    let top = over[words];
                    nodes.push(shown.move_to(Point::new(width - size.width, top)));
                    y = y.max(top + size.height);
                }
                for at in first_below..count {
                    let node = self.lay(tree, renderer, at, at_least(width, natural[at]));
                    y += over[at];
                    let height = node.size().height;
                    nodes.push(node.move_to(Point::new(0.0, y)));
                    y += height;
                }
                if let Plan::Card { over: kept, .. } = &mut self.plan {
                    *kept = over;
                }
                layout::Node::with_children(Size::new(width, y), nodes)
            }
            Plan::Fields { places, natural } => {
                let places = std::mem::take(places);
                let mut natural = std::mem::take(natural);
                let asked = limits.compression().width;
                if asked || natural.len() != count {
                    natural = (0..count)
                        .map(|at| self.natural(tree, renderer, at, max).width)
                        .collect();
                }
                let wish = wishes(&places, &natural);
                let gaps = GAP * (COLUMNS - 1) as f32;
                let width = if asked {
                    (wish.iter().sum::<f32>() + gaps).min(max)
                } else {
                    max
                };
                let columns = columns(wish, width);
                let start = |column: usize| columns[..column].iter().sum::<f32>() + GAP * column as f32;
                let mut nodes = Vec::with_capacity(count);
                let (mut y, mut height, mut row) = (0.0, 0.0_f32, 0);
                for (at, &(in_row, column, span)) in places.iter().enumerate() {
                    if in_row != row {
                        y += height + GAP;
                        (height, row) = (0.0, in_row);
                    }
                    let room = start(column + span) - GAP - start(column);
                    let node = self.lay(tree, renderer, at, at_least(room, natural[at]));
                    height = height.max(node.size().height);
                    nodes.push(node.move_to(Point::new(start(column), y)));
                }
                if let Plan::Fields {
                    places: kept,
                    natural: known,
                } = &mut self.plan
                {
                    (*kept, *known) = (places, natural);
                }
                layout::Node::with_children(Size::new(width, y + height), nodes)
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if matches!(self.plan, Plan::Strut) {
            return;
        }
        for ((part, state), layout) in self
            .parts
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            part.as_widget_mut()
                .operate(state, layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if matches!(self.plan, Plan::Strut) {
            return;
        }
        for ((part, state), layout) in self
            .parts
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            part.as_widget_mut().update(
                state, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if matches!(self.plan, Plan::Strut) {
            return mouse::Interaction::default();
        }
        self.parts
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((part, state), layout)| {
                part.as_widget()
                    .mouse_interaction(state, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if matches!(self.plan, Plan::Strut) {
            return;
        }
        for ((part, state), layout) in self
            .parts
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .filter(|(_, layout)| layout.bounds().intersects(viewport))
        {
            part.as_widget()
                .draw(state, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, Renderer>> {
        if matches!(self.plan, Plan::Strut) {
            return None;
        }
        iced::advanced::overlay::from_children(
            &mut self.parts,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, M: 'a> From<Card<'a, M>> for Element<'a, M> {
    fn from(card: Card<'a, M>) -> Self {
        Element::new(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_share_a_row_up_to_three() {
        // Three inline, two more, one of its own, one inline after it.
        let inline = [true, true, true, true, true, false, true];
        assert_eq!(
            places(&inline),
            [
                (0, 0, 4),
                (0, 4, 4),
                (0, 8, 4),
                (1, 0, 6),
                (1, 6, 6),
                (2, 0, 12),
                (3, 0, 12),
            ]
        );
    }

    /// The widths a browser gives the same fields (measured in Discord's
    /// own client).
    #[test]
    fn columns_share_the_room_as_a_browsers_do() {
        let places = places(&[true; 5]);
        let natural = [42.73, 36.23, 46.05, 65.16, 40.64];
        let columns = columns(wishes(&places, &natural), 253.58);
        let start = |column: usize| columns[..column].iter().sum::<f32>() + GAP * column as f32;
        for (column, x) in [(4, 88.34), (8, 170.09), (6, 129.27)] {
            assert!((start(column) - x).abs() < 0.1, "{column}: {}", start(column));
        }
        assert!((start(12) - GAP - 253.58).abs() < 0.1);
    }
}
