//! Two-finger swipe on a touchpad to go back and forward, as browsers do it.
//!
//! While the fingers are down an arrow follows them in from the edge, back
//! out if they turn back; past `THRESHOLD` it is armed. Lifting the fingers
//! decides: armed, it goes back (fingers moved right) or forward (left);
//! short of it, the arrow slides away and nothing happens. A gesture picks
//! its axis from its first few pixels and keeps it, so scrolling a list
//! never counts. A precision touchpad reports when the fingers lift; a
//! sideways wheel doesn't, so a short pause stands for it.
use std::time::{Duration, Instant};

/// Travel, in pixels, that arms the swipe.
pub const THRESHOLD: f32 = 110.;
/// Movement that decides a gesture's axis.
const DECIDE: f32 = 10.;
/// A sideways wheel's pause that ends its gesture.
pub const PAUSE: Duration = Duration::from_millis(220);
/// The arrow leaving after the fingers lift.
pub const LEAVE: Duration = Duration::from_millis(220);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Sideways,
    Vertical,
}

/// A gesture that has ended: where its arrow was, and whether it went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Left {
    pub from: f32,
    pub went: Option<Go>,
    pub at: Instant,
    pub id: u64,
}

#[derive(Default)]
pub struct Swipe {
    travel: f32,
    across: f32,
    down: f32,
    axis: Option<Axis>,
    last: Option<Instant>,
    left: Option<Left>,
    count: u64,
}

impl Swipe {
    /// Fingers down: a new gesture.
    pub fn start(&mut self) {
        let count = self.count;
        *self = Swipe { count, ..Swipe::default() };
    }

    /// Movement while the fingers are down (or a sideways wheel turns).
    pub fn scroll(&mut self, dx: f32, dy: f32, now: Instant) {
        if self.last.is_some_and(|last| now.duration_since(last) > PAUSE) {
            self.start();
        }
        self.last = Some(now);
        if self.left.is_some() || self.axis == Some(Axis::Vertical) {
            return;
        }
        if self.axis.is_none() {
            self.across += dx.abs();
            self.down += dy.abs();
            if self.across + self.down >= DECIDE {
                self.axis = Some(if self.across > self.down * 1.3 { Axis::Sideways } else { Axis::Vertical });
            }
        }
        self.travel += dx;
    }

    /// The fingers lifted (or the wheel paused): goes if armed. Once per
    /// gesture.
    pub fn release(&mut self, now: Instant) -> Option<Go> {
        if self.left.is_some() || self.axis != Some(Axis::Sideways) {
            return None;
        }
        let went = (self.travel.abs() >= THRESHOLD)
            .then_some(if self.travel > 0. { Go::Back } else { Go::Forward });
        self.count += 1;
        self.left = Some(Left { from: self.progress(), went, at: now, id: self.count });
        self.travel = 0.;
        went
    }

    /// Where the arrow is, -1 (forward, armed) to 1 (back, armed), with a
    /// little give beyond; 0 when no sideways gesture is under way.
    pub fn progress(&self) -> f32 {
        if self.left.is_some() || self.axis != Some(Axis::Sideways) {
            return 0.;
        }
        let x = self.travel / THRESHOLD;
        if x.abs() <= 1. {
            x
        } else {
            x.signum() * (1. + ((x.abs() - 1.) * 0.25).min(0.2))
        }
    }

    /// The gesture that just ended, while its arrow leaves.
    pub fn leaving(&self, now: Instant) -> Option<Left> {
        self.left.filter(|left| now.duration_since(left.at) < LEAVE)
    }
}

/// With `SEEK_SWIPE_LOG` set to a file, every scroll the files area sees
/// is written there: what a touchpad actually sends.
pub fn log(event: &gpui::ScrollEvent, dx: f32, dy: f32) {
    use std::io::Write as _;
    static FILE: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> =
        std::sync::OnceLock::new();
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let file = FILE.get_or_init(|| {
        let path = std::env::var_os("SEEK_SWIPE_LOG")?;
        std::fs::File::create(path).ok().map(std::sync::Mutex::new)
    });
    if let Some(file) = file {
        let ms = START.get_or_init(Instant::now).elapsed().as_millis();
        let kind = match event.delta {
            gpui::ScrollDelta::Pixels(_) => "px",
            gpui::ScrollDelta::Lines(_) => "lines",
        };
        let _ = writeln!(
            file.lock().unwrap(),
            "{ms} {kind} {:?} {dx:.1} {dy:.1}",
            event.touch_phase
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swipe(steps: &[(f32, f32)]) -> Swipe {
        let mut swipe = Swipe::default();
        swipe.start();
        let t = Instant::now();
        for &(dx, dy) in steps {
            swipe.scroll(dx, dy, t);
        }
        swipe
    }

    #[test]
    fn the_arrow_follows_the_fingers_and_lifting_decides() {
        let t = Instant::now();
        let mut s = swipe(&[(30., 0.); 2]);
        assert!((s.progress() - 60. / THRESHOLD).abs() < 1e-4);
        s.scroll(-40., 0., t);
        assert!(s.progress() < 60. / THRESHOLD, "turning back pulls it out");
        assert_eq!(s.release(t), None, "lifted short of the threshold");
        assert!(s.leaving(t).is_some_and(|l| l.went.is_none()));

        let mut s = swipe(&[(40., 0.); 4]);
        assert!(s.progress() >= 1.);
        assert_eq!(s.release(t), Some(Go::Back));
        assert_eq!(s.release(t), None, "once per gesture");
        let mut s = swipe(&[(-40., 1.); 4]);
        assert_eq!(s.release(t), Some(Go::Forward));
    }

    #[test]
    fn scrolling_never_counts() {
        let mut s = swipe(&[(5., 40.); 10]);
        assert_eq!(s.progress(), 0.);
        assert_eq!(s.release(Instant::now()), None);
    }

    #[test]
    fn the_arrow_gives_only_a_little_past_the_threshold() {
        let s = swipe(&[(100., 0.); 10]);
        assert!(s.progress() <= 1.2 + 1e-4);
    }

    #[test]
    fn a_wheel_pause_starts_a_new_gesture() {
        let mut s = Swipe::default();
        let t = Instant::now();
        for _ in 0..3 {
            s.scroll(60., 0., t);
        }
        assert_eq!(s.release(t), Some(Go::Back));
        s.scroll(60., 0., t + Duration::from_millis(500));
        assert!(s.progress() > 0.);
    }
}
