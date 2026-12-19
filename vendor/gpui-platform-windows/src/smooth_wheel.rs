//! Seek: a mouse wheel's notch glides instead of jumping.
//!
//! WHY (Quick Look's text and document previews, and the lists, jumped three
//! lines at a time under a wheel and felt rough next to apps that ease it):
//! a notch's lines are handed out over the next frames, quickly at first and
//! then slower, as browsers do. A touchpad already sends pixel deltas through
//! Direct Manipulation and is left alone; so is Ctrl (zoom) and a wheel with
//! fine-grained notches (a free-spinning or high-resolution wheel), whose
//! own events are already small.
use gpui::{Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
use std::cell::Cell;
use std::time::Instant;

/// Time constant of the glide: about 95% of a notch is out after 3 τ.
const TAU_SECS: f32 = 0.032;

#[derive(Default)]
pub(crate) struct SmoothWheel {
    /// Lines still to hand out, per axis.
    pending: Cell<Point<f32>>,
    last: Cell<Option<Instant>>,
    position: Cell<Point<Pixels>>,
    modifiers: Cell<Modifiers>,
}

impl SmoothWheel {
    /// Whether a notch of `lines` is eased, rather than sent at once.
    pub(crate) fn eases(lines: Point<f32>, modifiers: &Modifiers, wheel_delta_fraction: f32) -> bool {
        !modifiers.control && !modifiers.alt && wheel_delta_fraction.abs() >= 0.99 && (lines.x != 0. || lines.y != 0.)
    }

    /// Adds a notch. Returns the first slice, sent now so the wheel answers at once.
    pub(crate) fn push(&self, lines: Point<f32>, position: Point<Pixels>, modifiers: Modifiers) -> ScrollEvent {
        let mut pending = self.pending.get();
        // A turn the other way drops what was left of the last one.
        if pending.y * lines.y < 0. {
            pending.y = 0.;
        }
        if pending.x * lines.x < 0. {
            pending.x = 0.;
        }
        pending.x += lines.x;
        pending.y += lines.y;
        let first = Point { x: pending.x * 0.25, y: pending.y * 0.25 };
        self.pending.set(Point { x: pending.x - first.x, y: pending.y - first.y });
        self.last.set(Some(Instant::now()));
        self.position.set(position);
        self.modifiers.set(modifiers);
        event(first, position, modifiers)
    }

    /// The share of what is left that is due by now; None when nothing is left.
    pub(crate) fn step(&self) -> Option<ScrollEvent> {
        let pending = self.pending.get();
        if pending.x == 0. && pending.y == 0. {
            return None;
        }
        let now = Instant::now();
        let dt = self.last.get().map_or(0.016, |l| now.duration_since(l).as_secs_f32()).clamp(0.001, 0.1);
        self.last.set(Some(now));
        let share = 1. - (-dt / TAU_SECS).exp();
        let mut out = Point { x: pending.x * share, y: pending.y * share };
        let mut left = Point { x: pending.x - out.x, y: pending.y - out.y };
        // The tail goes out whole.
        if left.x.abs() < 0.02 && left.y.abs() < 0.02 {
            out = pending;
            left = Point { x: 0., y: 0. };
        }
        self.pending.set(left);
        Some(event(out, self.position.get(), self.modifiers.get()))
    }

    pub(crate) fn active(&self) -> bool {
        let p = self.pending.get();
        p.x != 0. || p.y != 0.
    }

    /// Mouse left the window, or another input took over: stop gliding.
    #[allow(dead_code)]
    pub(crate) fn stop(&self) {
        self.pending.set(Point { x: 0., y: 0. });
    }
}

fn event(lines: Point<f32>, position: Point<Pixels>, modifiers: Modifiers) -> ScrollEvent {
    ScrollEvent {
        position,
        delta: ScrollDelta::Lines(lines),
        modifiers,
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(e: &ScrollEvent) -> f32 {
        match e.delta {
            ScrollDelta::Lines(l) => l.y,
            _ => panic!(),
        }
    }

    #[test]
    fn a_notch_is_handed_out_whole_and_ends() {
        let wheel = SmoothWheel::default();
        let mut total = lines(&wheel.push(Point { x: 0., y: -3. }, Point::default(), Modifiers::default()));
        let mut steps = 0;
        while let Some(e) = wheel.step() {
            total += lines(&e);
            steps += 1;
            std::thread::sleep(std::time::Duration::from_millis(8));
            assert!(steps < 200);
        }
        assert!((total + 3.).abs() < 1e-4, "{total}");
        assert!(!wheel.active());
    }

    #[test]
    fn turning_back_drops_the_rest() {
        let wheel = SmoothWheel::default();
        wheel.push(Point { x: 0., y: -3. }, Point::default(), Modifiers::default());
        let first = lines(&wheel.push(Point { x: 0., y: 3. }, Point::default(), Modifiers::default()));
        assert!(first > 0.);
        let mut total = first;
        while let Some(e) = wheel.step() {
            total += lines(&e);
        }
        assert!((total - 3.).abs() < 1e-4, "{total}");
    }
}
