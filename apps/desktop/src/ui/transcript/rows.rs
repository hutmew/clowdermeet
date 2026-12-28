//! Rows of different heights inside something that scrolls, of which there can be thousands. Only those in sight are made.
//! The others keep the height that somebody expects of them, until they come near.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, ScrollHandle, Style, Window, point, px, relative, size,
};

/// So far beside what is in sight rows are made too. Tab leads from one to the next, and wants to find it there.
const BESIDE: Pixels = px(240.);

/// A row that comes into view brings others with it that nobody has measured, which moves it again.
const TRIES: u8 = 6;

/// Where the rows stand. It is kept from one picture to the next.
#[derive(Clone, Default)]
pub struct Heights(Rc<RefCell<Known>>);

#[derive(Default)]
struct Known {
    /// Of the column. With another one the rows wrap in other places.
    width: Pixels,
    /// The upper edge of each row, and the end of the last one. Empty until somebody has said how high they may be.
    edges: Vec<Pixels>,
    /// Those that were in the last picture.
    made: Vec<usize>,
    bring: Option<Bring>,
    /// How far below the beginning of what scrolls the first row was.
    begin: Option<Pixels>,
    /// The rows of the last picture, if there are others by now.
    before: Option<Before>,
}

struct Before {
    edges: Vec<Pixels>,
    /// For each row of now.
    was: Vec<Option<Was>>,
}

/// Which row of the last picture a row was.
#[derive(Clone, Copy)]
pub struct Was {
    pub row: usize,
    /// It looks as it did, so it is as high as it was.
    pub same: bool,
}

struct Bring {
    row: usize,
    to: To,
    tries: u8,
}

/// Where a row that is out of sight goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Middle,
    /// No further than it takes to see it.
    Edge,
}

impl Heights {
    /// There are other rows by now. `was` has one for each of them, or None for one that is new.
    pub fn change(&self, was: Vec<Option<Was>>) {
        let mut known = self.0.borrow_mut();
        let now = |row: usize| {
            was.iter()
                .position(|was| was.is_some_and(|was| was.row == row))
        };
        known.made = known.made.iter().filter_map(|row| now(*row)).collect();
        known.bring = known.bring.take().and_then(|bring| {
            let row = now(bring.row)?;
            Some(Bring { row, ..bring })
        });
        let edges = std::mem::take(&mut known.edges);
        known.before = match known.before.take() {
            // Nobody has seen those between.
            Some(Before { edges, was: first }) => {
                let was = was.into_iter().map(|was| {
                    let was = was?;
                    let first = (*first.get(was.row)?)?;
                    let same = was.same && first.same;
                    Some(Was { same, ..first })
                });
                let was = was.collect();
                Some(Before { edges, was })
            }
            None => (!edges.is_empty()).then_some(Before { edges, was }),
        };
    }

    /// Those that were in the last picture.
    pub fn made(&self) -> Vec<usize> {
        self.0.borrow().made.clone()
    }

    /// Scrolls to it with the next picture.
    pub fn bring(&self, row: usize, to: To) {
        let tries = TRIES;
        self.0.borrow_mut().bring = Some(Bring { row, to, tries });
    }

    fn fit(&self, count: usize, width: Pixels, expect: impl Fn() -> Vec<Pixels>) -> Pixels {
        let mut known = self.0.borrow_mut();
        let known = &mut *known;
        if known.width != width || known.edges.len() != count + 1 {
            if known.before.is_none() && !known.edges.is_empty() {
                let was = (0..count).map(|row| Some(Was { row, same: false }));
                known.before = Some(Before {
                    edges: std::mem::take(&mut known.edges),
                    was: was.collect(),
                });
            }
            let mut heights = expect();
            let before = known.before.as_ref().filter(|_| known.width == width);
            if let Some(Before { edges, was }) = before {
                for (height, was) in heights.iter_mut().zip(was) {
                    if let Some(Was { row, same: true }) = was {
                        *height = edges[row + 1] - edges[*row];
                    }
                }
            }
            known.width = width;
            known.edges = edges(heights.into_iter());
        }
        known.edges.last().copied().unwrap_or_default()
    }

    /// How far the rows have to move, so that what somebody reads stays where it is although something above it has
    /// become higher or lower. `begin` is where they begin in what scrolls, and `seen` where what is in sight begins in
    /// them.
    fn stay(&self, begin: Pixels, seen: Pixels) -> Pixels {
        let mut known = self.0.borrow_mut();
        let before = known.before.take();
        let Some(moved) = known.begin.replace(begin).map(|was| begin - was) else {
            return px(0.);
        };
        let seen = seen + moved;
        if seen <= px(0.) {
            // What is above them is in sight too, and may move them.
            return px(0.);
        }
        let Some(Before { edges, was }) = before else {
            return -moved;
        };
        let first = row_at(&edges, seen);
        let mut rows = was.iter().enumerate();
        let stays =
            rows.find_map(|(row, was)| Some((row, was.filter(|was| was.row >= first)?.row)));
        match stays {
            Some((now, was)) => edges[was] - known.edges[now] - moved,
            None => px(0.),
        }
    }
}

fn edges(heights: impl Iterator<Item = Pixels>) -> Vec<Pixels> {
    let mut end = px(0.);
    let below = heights.map(|height| {
        end += height;
        end
    });
    [px(0.)].into_iter().chain(below).collect()
}

/// The row that covers this place, or the one that is nearest to it.
fn row_at(edges: &[Pixels], place: Pixels) -> usize {
    let begun = edges.partition_point(|edge| *edge <= place);
    begun.saturating_sub(1).min(edges.len().saturating_sub(2))
}

type Expect = Rc<dyn Fn(Pixels, &App) -> Vec<Pixels>>;
type Make = Box<dyn FnMut(usize, &mut Window, &mut App) -> AnyElement>;

pub struct Rows {
    heights: Heights,
    count: usize,
    scroll: ScrollHandle,
    expect: Expect,
    make: Make,
    also: Vec<usize>,
    covered: Pixels,
}

/// `scroll` is that of whatever scrolls around them. `expect` says how high each may be in a column of this width.
pub fn rows(
    heights: &Heights,
    count: usize,
    scroll: &ScrollHandle,
    expect: impl Fn(Pixels, &App) -> Vec<Pixels> + 'static,
    make: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> Rows {
    Rows {
        heights: heights.clone(),
        count,
        scroll: scroll.clone(),
        expect: Rc::new(expect),
        make: Box::new(make),
        also: Vec::new(),
        covered: px(0.),
    }
}

impl Rows {
    /// These are made wherever they are. One has the keyboard, or somebody types into it.
    pub fn also(mut self, rows: impl IntoIterator<Item = usize>) -> Self {
        let count = self.count;
        self.also
            .extend(rows.into_iter().filter(|row| *row < count));
        self
    }

    /// So much at the upper edge of what is in sight has something else over it.
    pub fn covered(mut self, height: Pixels) -> Self {
        self.covered = height;
        self
    }

    /// Makes these rows, and takes over how high they are.
    fn make(
        &mut self,
        rows: impl IntoIterator<Item = usize>,
        made: &mut Vec<(usize, AnyElement)>,
        heights: &mut [Pixels],
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = self.heights.0.borrow().width;
        let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
        for row in rows {
            let mut element = (self.make)(row, window, cx);
            heights[row] = element.layout_as_root(room, window, cx).height;
            made.push((row, element));
        }
    }

    /// Moves what scrolls, so that a row comes to its place in the next picture. True once it is there.
    fn bring(&self, row: Range<Pixels>, to: To, seen: Range<Pixels>) -> bool {
        const BESIDE: Pixels = px(12.);
        let from = seen.start + self.covered;
        let by = match to {
            To::Middle => (from + seen.end) / 2. - (row.start + row.end) / 2.,
            To::Edge => {
                let below = (row.end + BESIDE - seen.end).max(px(0.));
                let above = (from + BESIDE - (row.start - below)).max(px(0.));
                above - below
            }
        };
        let mut offset = self.scroll.offset();
        let before = offset.y;
        offset.y = (before + by).clamp(-self.scroll.max_offset().y.max(px(0.)), px(0.));
        self.scroll.set_offset(offset);
        (offset.y - before).abs() < px(1.)
    }
}

impl Element for Rows {
    type RequestLayoutState = ();
    type PrepaintState = Vec<(usize, AnyElement)>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let (heights, count) = (self.heights.clone(), self.count);
        let expect = self.expect.clone();
        let layout = window.request_measured_layout(style, move |known, room, _, cx| {
            let width = known.width.unwrap_or(match room.width {
                AvailableSpace::Definite(width) => width,
                _ => px(0.),
            });
            size(width, heights.fit(count, width, || expect(width, cx)))
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if self.count == 0 {
            return Vec::new();
        }
        let mask = window.content_mask().bounds;
        let sight = mask.top() - bounds.top()..mask.bottom() - bounds.top();
        let begin = bounds.top() - self.scroll.offset().y;
        let stays = self.heights.stay(begin, sight.start);
        let seen = sight.start - stays..sight.end - stays;
        let (before, bring) = {
            let mut known = self.heights.0.borrow_mut();
            (known.edges.clone(), known.bring.take())
        };
        let bring = bring.filter(|bring| bring.row < self.count);
        let mut heights: Vec<_> = before.windows(2).map(|row| row[1] - row[0]).collect();
        let first = row_at(&before, seen.start - BESIDE);
        let last = row_at(&before, seen.end + BESIDE);
        let mut made = Vec::new();
        self.make(first..=last, &mut made, &mut heights, window, cx);
        // Those may be lower than somebody has expected, and then there is room for more.
        let mut next = last + 1;
        while next < self.count && edges(heights.iter().copied())[next] < seen.end + BESIDE {
            self.make([next], &mut made, &mut heights, window, cx);
            next += 1;
        }
        let also: BTreeSet<_> = std::mem::take(&mut self.also)
            .into_iter()
            .chain(bring.as_ref().map(|bring| bring.row))
            .filter(|row| !(first..next).contains(row))
            .collect();
        self.make(also, &mut made, &mut heights, window, cx);
        // Tab goes through them in this order.
        made.sort_by_key(|(row, _)| *row);

        let after = edges(heights.into_iter());
        // What is at the upper edge stays there, whatever turned out about the rows above it.
        let edge = row_at(&before, seen.start);
        let moved = stays + before[edge] - after[edge];
        for (row, element) in &mut made {
            let place = point(bounds.left(), bounds.top() + after[*row] + moved);
            element.prepaint_at(place, window, cx);
        }

        let mut both = before.iter().zip(&after);
        let mut is_settled =
            stays.abs() < px(0.1) && both.all(|(before, after)| (*before - *after).abs() < px(0.1));
        if self.scroll.bounds().size.height > px(0.) {
            if moved != px(0.) {
                let mut offset = self.scroll.offset();
                offset.y += moved;
                self.scroll.set_offset(offset);
            }
            if let Some(Bring { row, to, tries }) = bring {
                let place = after[row] + moved..after[row + 1] + moved;
                if !self.bring(place, to, sight) && tries > 0 {
                    is_settled = false;
                    let tries = tries - 1;
                    self.heights.0.borrow_mut().bring = Some(Bring { row, to, tries });
                }
            }
        }
        let mut known = self.heights.0.borrow_mut();
        known.edges = after;
        known.made = made.iter().map(|(row, _)| *row).collect();
        if !is_settled {
            window.request_animation_frame();
        }
        made
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        made: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (_, element) in made {
            element.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_belongs_to_a_row() {
        let edges = edges([10., 20., 30.].into_iter().map(px));
        assert_eq!(edges, [0., 10., 30., 60.].map(px));
        let rows =
            [-5., 0., 9., 10., 29., 30., 59., 60., 100.].map(|place| row_at(&edges, px(place)));
        assert_eq!(rows, [0, 0, 0, 1, 1, 2, 2, 2, 2]);
    }
}
