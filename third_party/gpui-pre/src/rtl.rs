//! Arke: a right-to-left user interface, by mirroring each window as a whole.
//!
//! Views are laid out, painted and hit-tested as they are for a left-to-right language. Only at
//! the window's edge is anything turned around: what is painted is mirrored left to right as it
//! goes into the [`Scene`](crate::Scene), and the positions the platform gives and asks for are
//! mirrored on their way in and out. It is what Windows does for `WS_EX_LAYOUTRTL`, and no view
//! has to know of it.
//!
//! - Text and pictures keep their own direction and only change places. Each line of text is
//!   mirrored as one box ([`crate::Window::with_unmirrored`]), so what starts on the left of its
//!   box starts on the right.
//! - Icons keep theirs too, except the ones that point somewhere ([`set_directional_icons`]).
//! - The left and right arrow keys trade places, except with Alt. A text field whose text runs
//!   left to right takes that back.

use crate::{
    Bounds, Corners, Edges, FileDropEvent, Pixels, PlatformInput, Point, ScaledPixels, ScrollDelta,
    TransformationMatrix,
};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

#[cfg(not(any(test, feature = "test-support")))]
static RIGHT_TO_LEFT: AtomicBool = AtomicBool::new(false);
// Tests run side by side in one process, each on a thread of its own.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static RIGHT_TO_LEFT: AtomicBool = const { AtomicBool::new(false) };
}
static DIRECTIONAL_ICONS: OnceLock<fn(&str) -> bool> = OnceLock::new();

/// Mirrors every window from its next frame on, for a user interface in a right-to-left language.
/// Returns whether that is a change; the caller then drops cached text layouts and redraws.
pub fn set_right_to_left(on: bool) -> bool {
    with_flag(|flag| flag.swap(on, Ordering::Relaxed) != on)
}

/// Whether windows are mirrored, for a user interface in a right-to-left language.
pub fn right_to_left() -> bool {
    with_flag(|flag| flag.load(Ordering::Relaxed))
}

#[cfg(not(any(test, feature = "test-support")))]
fn with_flag<R>(f: impl FnOnce(&AtomicBool) -> R) -> R {
    f(&RIGHT_TO_LEFT)
}

#[cfg(any(test, feature = "test-support"))]
fn with_flag<R>(f: impl FnOnce(&AtomicBool) -> R) -> R {
    RIGHT_TO_LEFT.with(f)
}

/// Sets which SVG icons, by asset path, point in a direction and are mirrored with the window.
/// Only the first call counts.
pub fn set_directional_icons(points_somewhere: fn(&str) -> bool) {
    DIRECTIONAL_ICONS.get_or_init(|| points_somewhere);
}

pub(crate) fn is_directional_icon(path: &str) -> bool {
    DIRECTIONAL_ICONS.get().is_some_and(|is| is(path))
}

/// Whether `text` is laid out as a right-to-left paragraph: in a right-to-left user interface,
/// text with a right-to-left letter in it, wherever it starts ("Arke" may begin a Hebrew
/// sentence). A path or an address stays left to right whatever its folders are called.
pub fn is_right_to_left_paragraph(text: &str) -> bool {
    right_to_left() && !is_address(text) && text.chars().any(is_right_to_left_letter)
}

fn is_address(text: &str) -> bool {
    let text = text.trim_start();
    let mut chars = text.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.next() == Some(':')
        && matches!(chars.next(), None | Some('\\' | '/'));
    let scheme = text.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric())
    });
    drive || scheme || text.starts_with("\\\\") || text.starts_with('/')
}

/// A letter of a right-to-left script: the blocks Unicode gives them.
fn is_right_to_left_letter(c: char) -> bool {
    matches!(c,
        '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}'
        | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
        && c.is_alphabetic()
}

/// How a scene turns what is painted into it around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mirror {
    /// The window's width, in device pixels.
    pub(crate) width: f32,
    /// The left and right edges, added up, of the box being painted that is moved to its mirrored
    /// place but keeps its inside as it is.
    pub(crate) unmirrored: Option<f32>,
}

impl Mirror {
    /// How far right things in the unmirrored box move, in whole pixels so glyphs stay sharp.
    pub(crate) fn shift(&self) -> Option<f32> {
        self.unmirrored.map(|edges| (self.width - edges).round())
    }

    /// `bounds` where they are mirrored to, whatever is being painted.
    pub(crate) fn across(&self, mut bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        bounds.origin.x = ScaledPixels(self.width - bounds.origin.x.0 - bounds.size.width.0);
        bounds
    }

    /// `bounds` where they are painted.
    pub(crate) fn bounds(&self, mut bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        match self.shift() {
            Some(shift) => {
                bounds.origin.x = ScaledPixels(bounds.origin.x.0 + shift);
                bounds
            }
            None => self.across(bounds),
        }
    }

    pub(crate) fn corners(&self, corners: Corners<ScaledPixels>) -> Corners<ScaledPixels> {
        if self.unmirrored.is_some() {
            return corners;
        }
        Corners {
            top_left: corners.top_right,
            top_right: corners.top_left,
            bottom_right: corners.bottom_left,
            bottom_left: corners.bottom_right,
        }
    }

    pub(crate) fn edges(&self, edges: Edges<ScaledPixels>) -> Edges<ScaledPixels> {
        if self.unmirrored.is_some() {
            return edges;
        }
        Edges {
            left: edges.right,
            right: edges.left,
            ..edges
        }
    }

    /// `matrix`, which turns or scales a sprite in place, for the sprite moved from `from` to `to`.
    pub(crate) fn moved(
        matrix: TransformationMatrix,
        from: Bounds<ScaledPixels>,
        to: Bounds<ScaledPixels>,
    ) -> TransformationMatrix {
        let by = to.origin.x.0 - from.origin.x.0;
        let [[xx, _], [yx, _]] = matrix.rotation_scale;
        TransformationMatrix {
            translation: [
                matrix.translation[0] + by - xx * by,
                matrix.translation[1] - yx * by,
            ],
            ..matrix
        }
    }

    /// `matrix` followed by the mirroring of the window: the sprite itself is mirrored.
    pub(crate) fn flipped(&self, matrix: TransformationMatrix) -> TransformationMatrix {
        TransformationMatrix {
            rotation_scale: [[-1., 0.], [0., 1.]],
            translation: [self.width, 0.],
        }
        .compose(matrix)
    }
}

/// `position` in a window `width` wide, mirrored: from the platform's place to the views' and back.
pub(crate) fn mirror_point(position: Point<Pixels>, width: Pixels) -> Point<Pixels> {
    Point {
        x: width - position.x,
        y: position.y,
    }
}

/// [`mirror_point`] for a rectangle.
pub(crate) fn mirror_bounds(mut bounds: Bounds<Pixels>, width: Pixels) -> Bounds<Pixels> {
    bounds.origin.x = width - bounds.right();
    bounds
}

/// The positions and sideways movements of `event`, from the platform's to the views'.
pub(crate) fn mirror_input(event: &mut PlatformInput, width: Pixels) {
    let flip = |position: &mut Point<Pixels>| *position = mirror_point(*position, width);
    match event {
        PlatformInput::MouseDown(e) => flip(&mut e.position),
        PlatformInput::MouseUp(e) => flip(&mut e.position),
        PlatformInput::MousePressure(e) => flip(&mut e.position),
        PlatformInput::MouseMove(e) => flip(&mut e.position),
        PlatformInput::MouseExited(e) => flip(&mut e.position),
        PlatformInput::Scroll(e) => {
            flip(&mut e.position);
            // Shift with the wheel comes as a sideways scroll: down goes on to what follows.
            if !e.modifiers.shift {
                match &mut e.delta {
                    ScrollDelta::Pixels(delta) => delta.x = -delta.x,
                    ScrollDelta::Lines(delta) => delta.x = -delta.x,
                }
            }
        }
        PlatformInput::Pinch(e) => flip(&mut e.position),
        PlatformInput::LongPress(e) => {
            flip(&mut e.start_position);
            flip(&mut e.position);
        }
        PlatformInput::TouchDrag(e) => {
            flip(&mut e.start_position);
            flip(&mut e.position);
        }
        PlatformInput::BackGesture(e) => flip(&mut e.start_position),
        PlatformInput::Touch(e) => {
            flip(&mut e.position);
            if let Some(predicted) = &mut e.predicted_position {
                flip(predicted);
            }
        }
        PlatformInput::FileDrop(
            FileDropEvent::Entered { position, .. }
            | FileDropEvent::Pending { position }
            | FileDropEvent::Submit { position },
        ) => flip(position),
        PlatformInput::FileDrop(FileDropEvent::Exited | FileDropEvent::Ended)
        | PlatformInput::KeyDown(_)
        | PlatformInput::KeyUp(_)
        | PlatformInput::ModifiersChanged(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{point, px, size};

    fn mirror(unmirrored: Option<f32>) -> Mirror {
        Mirror {
            width: 100.,
            unmirrored,
        }
    }

    fn at(x: f32, width: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(0.)),
            size: size(ScaledPixels(width), ScaledPixels(10.)),
        }
    }

    #[test]
    fn a_box_goes_to_the_other_side_and_a_line_of_text_moves_whole() {
        assert_eq!(mirror(None).bounds(at(10., 20.)), at(70., 20.));
        // A line from 10 to 40 goes to 60..90, a glyph 5 into it stays 5 into it.
        assert_eq!(mirror(Some(50.)).bounds(at(15., 5.)), at(65., 5.));
    }

    #[test]
    fn a_turned_icon_turns_about_its_own_place_after_it_moved() {
        let quarter = TransformationMatrix::unit()
            .translate(point(ScaledPixels(20.), ScaledPixels(5.)))
            .rotate(crate::radians(std::f32::consts::FRAC_PI_2))
            .translate(point(ScaledPixels(-20.), ScaledPixels(-5.)));
        let from = at(15., 10.);
        let to = mirror(None).bounds(from);
        let moved = Mirror::moved(quarter, from, to).transform_bounds(to);
        assert!((moved.origin.x.0 - to.origin.x.0).abs() < 0.001, "{moved:?}");
        assert!((moved.origin.y.0).abs() < 0.001, "{moved:?}");
        let flipped = mirror(None).flipped(quarter).transform_bounds(from);
        assert!((flipped.origin.x.0 - to.origin.x.0).abs() < 0.001);
    }

    #[test]
    fn a_point_mirrored_twice_is_where_it_was() {
        let at = point(px(12.), px(7.));
        assert_eq!(mirror_point(mirror_point(at, px(80.)), px(80.)), at);
    }

    /// A red box at the left of the window with text in it, which counts the clicks on it.
    struct Boxed(std::rc::Rc<std::cell::Cell<usize>>);

    impl crate::Render for Boxed {
        fn render(
            &mut self,
            _: &mut crate::Window,
            _: &mut crate::Context<Self>,
        ) -> impl crate::IntoElement {
            use crate::{InteractiveElement as _, ParentElement as _, Styled as _};
            let clicks = self.0.clone();
            crate::div().size_full().child(
                crate::div()
                    .absolute()
                    .left(px(10.))
                    .top(px(10.))
                    .w(px(100.))
                    .h(px(20.))
                    .bg(crate::red())
                    .border_l_2()
                    .border_color(crate::blue())
                    .on_mouse_down(crate::MouseButton::Left, move |_, _, _| {
                        clicks.set(clicks.get() + 1);
                    })
                    .child("abc"),
            )
        }
    }

    #[crate::test]
    fn a_right_to_left_window_paints_and_takes_the_mouse_on_the_other_side(
        cx: &mut crate::TestAppContext,
    ) {
        let clicks = std::rc::Rc::<std::cell::Cell<usize>>::default();
        let (_, cx) = cx.add_window_view(|_, _| Boxed(clicks.clone()));
        let press = |x: Pixels, window: &mut crate::Window, cx: &mut crate::App| {
            let event = crate::MouseDownEvent {
                button: crate::MouseButton::Left,
                position: point(x, px(15.)),
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_platform_event(PlatformInput::MouseDown(event), cx);
        };
        cx.update(|window, cx| {
            press(px(20.), window, cx);
            assert_eq!(clicks.get(), 1);
            assert!(cx.text_system().set_right_to_left(true));
            window.refresh();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let (width, scale) = (window.viewport_size().width, window.scale_factor());
            let scene = &window.rendered_frame.scene;
            let painted = |color: crate::Hsla| {
                let quad = scene
                    .quads
                    .iter()
                    .find(|quad| quad.background == color.into())
                    .expect("the box is painted");
                quad.bounds.intersect(&quad.content_mask.bounds)
            };
            // The border is a strip of its own, on the right now.
            assert_eq!(painted(crate::red()).left(), (width - px(110.)).scale(scale));
            assert_eq!(painted(crate::blue()).right(), (width - px(10.)).scale(scale));
            assert_eq!(painted(crate::blue()).size.width, px(2.).scale(scale));
            press(px(20.), window, cx);
            assert_eq!(clicks.get(), 1, "nothing is there any more");
            press(width - px(20.), window, cx);
            assert_eq!(clicks.get(), 2);
            cx.text_system().set_right_to_left(false);
        });
    }

    #[test]
    fn a_path_is_an_address_and_a_sentence_is_not() {
        for text in ["C:\\\u{5d0}", "\\\\nas\\\u{5d0}", "/home/\u{5d0}", "https://\u{5d0}"] {
            assert!(is_address(text), "{text}");
        }
        for text in ["Arke \u{5d0}", "\u{5d0} C:\\", "a: \u{5d0}", ""] {
            assert!(!is_address(text), "{text}");
        }
    }
}
