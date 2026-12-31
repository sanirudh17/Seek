//! Seek: one material for the parts a hand moves, after Solid Glass. A track
//! or an empty box is a groove cut into the surface, what fills it is a pane
//! with one even rim, and the knob is the brightest pane of all.
use gpui::{BoxShadow, Hsla, hsla, point, px};

fn line(color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: true,
    }
}
fn cast(color: Hsla, y: f32, blur: f32, inset: bool) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset,
    }
}
/// The inside of a groove, on a surface whose words are `ink`.
pub fn groove(ink: Hsla) -> Vec<BoxShadow> {
    let dark = ink.l > 0.5;
    vec![
        line(ink.opacity(if dark { 0.10 } else { 0.12 })),
        cast(hsla(0., 0., 0., if dark { 0.40 } else { 0.10 }), 0., 2., true),
    ]
}
/// The rim of whatever fills a groove, or of a control that is on.
pub fn rim(ink: Hsla) -> Vec<BoxShadow> {
    vec![line(if ink.l > 0.5 {
        hsla(0., 0., 1., 0.20)
    } else {
        hsla(0., 0., 1., 0.28)
    })]
}
/// Light held inside a pane that fills a groove: a soft glow in from every
/// side, a little more of it above and a little shade below.
pub fn depth() -> Vec<BoxShadow> {
    vec![
        line(hsla(0., 0., 1., 0.16)),
        cast(hsla(0., 0., 1., 0.26), 0., 4., true),
        cast(hsla(0., 0., 0., 0.14), -5., 6., true),
    ]
}
/// What floats over the window (menus, pop-ups, dialogs): the same pane as the
/// toolbar and the search bar, with its light held inside, plus the one soft
/// drop that lifts it. `strength` rises to 1 while it opens.
pub fn floating(ink: Hsla, strength: f32) -> Vec<BoxShadow> {
    let k = strength.clamp(0., 1.);
    let white = |a: f32| hsla(0., 0., 1., a * k);
    let black = |a: f32| hsla(0., 0., 0., a * k);
    let wide = |color: Hsla, y: f32, blur: f32, spread: f32| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    if ink.l > 0.5 {
        vec![
            cast(white(0.115), 0., 9., true),
            cast(white(0.050), 14., 22., true),
            cast(black(0.18), -14., 22., true),
            wide(black(0.30), 2., 4., 0.),
            wide(black(0.50), 16., 34., -10.),
        ]
    } else {
        vec![
            cast(ink.opacity(0.055 * k), 0., 9., true),
            cast(white(0.75), 12., 20., true),
            cast(ink.opacity(0.035 * k), -12., 20., true),
            wide(ink.opacity(0.06 * k), 2., 4., 0.),
            wide(ink.opacity(0.20 * k), 16., 34., -10.),
        ]
    }
}
/// The row under the pointer in a floating pane: a clear pane of its own.
pub fn row(ink: Hsla) -> Vec<BoxShadow> {
    let dark = ink.l > 0.5;
    vec![
        line(ink.opacity(if dark { 0.10 } else { 0.09 })),
        cast(hsla(0., 0., 1., if dark { 0.07 } else { 0.55 }), 0., 6., true),
    ]
}
/// The rim of a floating pane that has no border of its own.
pub fn edge(ink: Hsla, strength: f32) -> BoxShadow {
    line(ink.opacity(if ink.l > 0.5 { 0.15 } else { 0.13 } * strength.clamp(0., 1.)))
}
/// A knob stands just proud of its track.
pub fn knob() -> Vec<BoxShadow> {
    vec![
        line(hsla(0., 0., 0., 0.07)),
        cast(hsla(0., 0., 0., 0.28), 1., 2., false),
        cast(hsla(0., 0., 0., 0.16), 2., 6., false),
    ]
}
/// The knob itself, bright on every palette.
pub fn knob_color() -> Hsla {
    hsla(0., 0., 0.985, 1.)
}
