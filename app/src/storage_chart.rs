//! Storage's one chart: the drive as a tall band. Every palette has its own set
//! of colours led by its accent (`appearance::kind_colors`); each kind of file
//! keeps its colour wherever it falls, parted from the next by a clean gap;
//! free space is the open track beyond. What the ticked cleanup would give
//! back is drawn as hatched space at the end of the used part, before anything
//! is touched.
use super::*;
use crate::appearance::Palette;

pub(super) const HEIGHT: f32 = 56.;
const RADIUS: f32 = 14.;
/// The clear space between two kinds.
const GAP: f32 = 2.;

/// One stretch of the band, as shares of its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stretch {
    /// The kind of file; None for used space the index can't name.
    pub kind: Option<usize>,
    pub from: f32,
    pub to: f32,
}

/// Lays the kinds out, largest first. `whole` is the drive's size and `used`
/// what Windows says is taken; the kinds never claim more than that (hard
/// links and compressed files count more in the index than they take).
pub(super) fn stretches(kinds: &[(usize, u64)], used: u64, whole: u64) -> Vec<Stretch> {
    let measured: u64 = kinds.iter().map(|(_, bytes)| *bytes).sum();
    let whole = whole.max(1) as f64;
    let fit = if measured > used { used as f64 / measured.max(1) as f64 } else { 1. };
    let mut at = 0f64;
    let mut out = vec![];
    for (kind, bytes) in kinds.iter().filter(|(_, bytes)| *bytes > 0) {
        let to = at + *bytes as f64 * fit / whole;
        out.push(Stretch { kind: Some(*kind), from: at as f32, to: to.min(1.) as f32 });
        at = to;
    }
    let end = used as f64 / whole;
    // Under a thousandth of the drive is rounding, not a kind of its own.
    if end - at > 0.001 {
        out.push(Stretch { kind: None, from: at as f32, to: end.min(1.) as f32 });
    }
    out
}

/// A colour as the band and the key paint it, with a slight fall across it.
pub(super) fn paint(color: Hsla) -> Background {
    let from = Hsla { l: (color.l + (1. - color.l) * 0.10).min(1.), ..color };
    linear_gradient(100., linear_color_stop(from, 0.), linear_color_stop(color, 1.))
}

/// The band itself. `back` is the share the cleanup would free, `lit` the
/// kind pointed at in the key or on the band, `grown` 0 to 1 as it arrives.
pub(super) fn band(
    stretches: Vec<Stretch>,
    back: f32,
    lit: Option<usize>,
    grown: f32,
    colors: [Hsla; 10],
    p: Palette,
) -> impl IntoElement {
    canvas(|_, _, _| (), move |b, _, window, _| {
        let (x, y) = (f32::from(b.origin.x).round(), f32::from(b.origin.y).round());
        let (w, h) = (f32::from(b.size.width).round(), f32::from(b.size.height).round());
        let block = |from: f32, to: f32| {
            Bounds::new(point(px(x + from), px(y)), size(px((to - from).max(0.)), px(h)))
        };
        window.paint_quad(fill(block(0., w), p.text.opacity(0.06)).corner_radii(px(RADIUS)));
        // Opaque underneath, so a dimmed kind doesn't show the track's edge.
        let at: Vec<(f32, f32, Hsla)> = stretches
            .iter()
            .map(|s| {
                let c = match s.kind {
                    Some(kind) => colors[kind],
                    // Used space the index can't name.
                    None => p.settings_card.blend(p.text.opacity(0.16)),
                };
                let c = match lit {
                    Some(lit) if s.kind != Some(lit) => c.opacity(0.26),
                    _ => c,
                };
                ((s.from * w * grown).round(), (s.to * w * grown).round(), c)
            })
            .collect();
        let full = stretches.last().is_some_and(|s| s.to > 0.995);
        let last = at.len().saturating_sub(1);
        for (i, (from, to, c)) in at.iter().enumerate() {
            // The gap comes out of the wider pane, so a sliver stays visible.
            let to = if i < last && to - from > GAP + 1. { to - GAP } else { *to };
            // A sliver at either end is cut from a pane wide enough to carry
            // the band's curve.
            let (first, end) = (i == 0, i == last && full);
            let left = if end { from.min(to - RADIUS * 2.) } else { *from };
            let right = if first { to.max(from + RADIUS * 2.) } else { to };
            let corner = |round: bool| px(if round { RADIUS } else { 4. });
            let corners = Corners {
                top_left: corner(first),
                bottom_left: corner(first),
                top_right: corner(end),
                bottom_right: corner(end),
            };
            window.with_content_mask(Some(ContentMask { bounds: block(*from, to) }), |window| {
                window.paint_quad(fill(block(left, right), paint(*c)).corner_radii(corners));
            });
        }
        if back > 0. && let Some((_, end, _)) = at.last() {
            let from = (end - (back * w).max(3.)).max(0.).round();
            let corners = Corners {
                top_left: px(4.),
                bottom_left: px(4.),
                top_right: px(4.),
                bottom_right: px(4.),
            };
            window.paint_quad(fill(block(from, *end), p.settings_card).corner_radii(corners));
            window.paint_quad(
                fill(block(from, *end), pattern_slash(p.accent.opacity(0.7), 1.5, 5.)).corner_radii(corners),
            );
        }
    })
    .w_full()
    .h(px(HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::stretches;

    #[test]
    fn kinds_share_the_drive_and_the_rest_is_said_to_be_unnamed() {
        let all = stretches(&[(4, 300), (1, 100), (2, 0)], 500, 1000);
        assert_eq!(all.len(), 3);
        assert_eq!((all[0].kind, all[0].from, all[0].to), (Some(4), 0., 0.3));
        assert_eq!((all[1].from, all[1].to), (0.3, 0.4));
        assert_eq!((all[2].kind, all[2].to), (None, 0.5));
    }

    #[test]
    fn kinds_never_claim_more_than_is_used() {
        let all = stretches(&[(0, 600), (1, 600)], 600, 1000);
        assert_eq!(all.len(), 2);
        assert!((all[1].to - 0.6).abs() < 0.0001);
    }

    #[test]
    fn a_folder_fills_its_own_band() {
        let all = stretches(&[(0, 75), (1, 25)], 100, 100);
        assert_eq!((all.len(), all[1].to), (2, 1.));
    }
}
