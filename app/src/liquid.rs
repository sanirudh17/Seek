//! Seek's glass controls: how `appearance::Glass` is drawn. A body lit from
//! above (a gradient), a 1px rim, an inner highlight along the top edge
//! where light enters the glass, a faint inner shade along the bottom that
//! gives it thickness, and a soft lift off the window.
use crate::appearance::Glass;
use gpui::*;

fn shade(a: f32) -> Hsla {
    hsla(0., 0., 0., a)
}
fn light(a: f32) -> Hsla {
    hsla(0., 0., 1., a)
}
fn body(top: Hsla, bottom: Hsla) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(top, 0.),
        linear_color_stop(bottom, 1.),
    )
}
fn edge_light(g: &Glass, strength: f32) -> Vec<BoxShadow> {
    // Light themes: the highlight is white on white, so the shade carries it.
    let dark = g.dark;
    vec![
        BoxShadow {
            color: light(if dark { 0.075 } else { 0.7 } * strength),
            offset: point(px(0.), px(1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        },
        BoxShadow {
            color: shade(if dark { 0.12 } else { 0.03 } * strength),
            offset: point(px(0.), px(-1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        },
    ]
}

/// Raised glass: toolbar groups, the search capsule, the active tab.
pub fn raised<E: Styled>(d: E, g: &Glass) -> E {
    let mut shadows = edge_light(g, 0.7);
    // Just enough lift to sit on the bar, not float above it.
    shadows.push(BoxShadow {
        color: shade(0.08 * g.lift),
        offset: point(px(0.), px(1.)),
        blur_radius: px(2.),
        spread_radius: px(0.),
        inset: false,
    });
    d.bg(body(g.top, g.bottom))
        .border_1()
        .border_color(g.rim)
        .shadow(shadows)
}

/// The selected control (the open tab, the selected place, the active
/// toolbar button): it keeps its own quiet fill and only catches a faint
/// line of light along its top edge, a hint of glass, nothing more.
pub fn sheen<E: Styled>(d: E, g: &Glass) -> E {
    d.shadow(vec![BoxShadow {
        color: light(if g.dark { 0.07 } else { 0.6 }),
        offset: point(px(0.), px(1.)),
        blur_radius: px(0.),
        spread_radius: px(0.),
        inset: true,
    }])
}
