//! Seek's glass controls: how `appearance::Glass` is drawn. All of the depth
//! is inside the pane: light bends in from the rim, evenly on every side; the
//! body is a little brighter above than below, which gives it thickness. The
//! rim is one even line, and nothing that sits on the window casts a shadow
//! under itself; only what floats over the files does.
use crate::appearance::{Glass, Palette};
use gpui::*;

fn shade(a: f32) -> Hsla {
    hsla(0., 0., 0., a)
}
/// A line of `width` just inside the edge, equal on all four sides.
fn ring(color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: true,
    }
}

/// Light held inside a pane. `glow` is the light bending in from the rim,
/// `light` falls through the upper half and `shade` gathers in the lower one.
/// All three are wide and soft, so no edge of the pane shines on its own.
fn depth(glow: Hsla, light: Hsla, shade: Hsla) -> Vec<BoxShadow> {
    let inner = |color: Hsla, y: f32, blur: f32| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: true,
    };
    vec![inner(glow, 0., 7.), inner(light, 10., 14.), inner(shade, -10., 14.)]
}
fn white(a: f32) -> Hsla {
    hsla(0., 0., 1., a)
}
/// The light in a pane, as strong as the Glass effect setting asks.
fn soften(mut inside: Vec<BoxShadow>, strength: f32) -> Vec<BoxShadow> {
    for light in &mut inside {
        light.color.a *= strength;
    }
    inside
}

/// Raised glass: toolbar groups, the search capsule, the view switch.
pub fn raised<E: Styled>(d: E, g: &Glass) -> E {
    let inside = if g.dark {
        depth(white(0.10 * g.lift), white(0.055 * g.lift), shade(0.16 * g.lift))
    } else {
        depth(shade(0.035), white(0.70), shade(0.045))
    };
    d.bg(g.body).border_1().border_color(g.rim).shadow(soften(inside, g.strength))
}

/// Everything that floats over the files (the selection bar, the undo pill,
/// the shelf, menus' own panels, dialogs): one opaque body, one hairline and
/// one soft drop, so every pop-up is clearly the same material.
pub fn float<E: Styled>(d: E, p: Palette) -> E {
    d.bg(crate::appearance::modal_surface(p))
        .border_1()
        .border_color(crate::appearance::float_edge(p))
        .text_color(p.text)
        .shadow(float_shadow(p))
}
/// The edge light and the soft drop of everything that floats.
pub fn float_shadow(p: Palette) -> Vec<BoxShadow> {
    gpui_component::finish::floating(p.text, 1.)
}

/// What a button is for. All three are the same material: a solid pane with
/// one even rim and its depth inside (after Solid Glass), never a flat block
/// of colour, a coloured outline or a shadow under the button.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The action a pop-up is for: the denser, brighter pane.
    Main,
    /// Everything else.
    Plain,
    /// Deletes or overwrites: the pane, tinted red.
    Danger,
}
pub struct Finish {
    pub body: Hsla,
    pub hover: Hsla,
    pub press: Hsla,
    pub rim: Hsla,
    pub text: Hsla,
    pub shadow: Vec<BoxShadow>,
}
/// How a button is finished on this palette. Bodies are opaque, mixed over
/// the pop-up's own surface, so words never compete with what is behind.
pub fn pane(kind: Pane, p: Palette) -> Finish {
    let dark = p.text.l > 0.5;
    let under = crate::appearance::modal_surface(p);
    // Beside tinted frost a nearly neutral body looks like the opposite hue.
    let under = if dark { Hsla { s: (under.s * 2.).min(0.30), ..under } } else { under };
    let ink = |a: f32| under.blend(p.text.opacity(a));
    let main = |a: f32| ink(a).blend(p.accent.opacity(if dark { 0.09 } else { 0.10 }));
    let red: Hsla = rgb(0xe5484d).into();
    let danger = |a: f32| under.blend(red.opacity(a));
    let (body, hover, press, rim, text) = match (kind, dark) {
        (Pane::Main, true) => (main(0.17), main(0.23), main(0.13), p.text.opacity(0.27), p.text),
        (Pane::Main, false) => (main(0.09), main(0.14), main(0.18), p.text.opacity(0.24), p.text),
        (Pane::Plain, true) => (ink(0.07), ink(0.12), ink(0.05), p.text.opacity(0.13), p.text),
        (Pane::Plain, false) => (hsla(0., 0., 1., 1.), ink(0.04), ink(0.08), p.text.opacity(0.13), p.text),
        (Pane::Danger, true) => {
            (danger(0.30), danger(0.40), danger(0.24), red.opacity(0.55), rgb(0xffdcdc).into())
        }
        (Pane::Danger, false) => {
            (danger(0.12), danger(0.18), danger(0.24), red.opacity(0.45), rgb(0xa3161c).into())
        }
    };
    let shadow = match (kind, dark) {
        (Pane::Plain, true) => depth(white(0.085), white(0.045), shade(0.14)),
        (Pane::Main, true) => depth(white(0.15), white(0.075), shade(0.16)),
        (Pane::Danger, true) => depth(red.opacity(0.42), white(0.06), shade(0.18)),
        (Pane::Danger, false) => depth(red.opacity(0.16), white(0.45), red.opacity(0.07)),
        (_, false) => depth(p.text.opacity(0.05), white(0.60), p.text.opacity(0.055)),
    };
    Finish { body, hover, press, rim, text, shadow: soften(shadow, p.glass.strength) }
}
/// The finish on anything that holds still: a split button's shared shell.
pub fn dress<E: Styled>(d: E, kind: Pane, p: Palette) -> E {
    let f = pane(kind, p);
    d.bg(f.body)
        .border_1()
        .border_color(f.rim)
        .text_color(f.text)
        .font_weight(FontWeight::MEDIUM)
        .shadow(f.shadow)
}
/// The finish on an element that is pressed.
pub fn pressable<E: Styled + InteractiveElement>(d: E, kind: Pane, p: Palette) -> E {
    let hover = pane(kind, p).hover;
    dress(d, kind, p).hover(move |s| s.bg(hover))
}
/// The same finish on the component library's button.
pub fn button(
    b: gpui_component::button::Button,
    kind: Pane,
    p: Palette,
    cx: &App,
) -> gpui_component::button::Button {
    use gpui_component::button::{ButtonCustomVariant, ButtonVariants};
    let f = pane(kind, p);
    b.custom(
        ButtonCustomVariant::new(cx)
            .color(f.body)
            .border(f.rim)
            .foreground(f.text)
            .hover(f.hover)
            .active(f.press),
    )
    .border_1()
    .font_weight(FontWeight::MEDIUM)
    .shadow(f.shadow)
}
/// What you read or work in: one card floating on the frosted window, with
/// the same hairline all round. The sidebar, tabs and tools stay on the frost.
pub fn card<E: Styled>(d: E, p: Palette) -> E {
    let dark = p.text.l > 0.5;
    d.bg(p.pane)
        .rounded(crate::tokens::RADIUS_CARD)
        .border_1()
        .border_color(p.text.opacity(if dark { 0.10 } else { 0.09 }))
}
/// The gap between the card and the window's edge.
pub const CARD_GAP: f32 = 8.;
/// The line numbers beside code, in a pane of the same glass that is part of
/// the box around the code: it fills the box's edge and shares its corners
/// (`radius`, inside the border; 0 where the box has straight sides there).
pub fn numbers(p: Palette, size: f32, radius: Pixels) -> gpui_component::input::GutterStyle {
    let rim = p.line;
    // Over a card, so mixed from it: a clear step up from the code's surface.
    let body = if p.text.l > 0.5 {
        p.text.opacity(0.055).blend(p.accent.opacity(0.05))
    } else {
        p.accent.opacity(0.05).blend(p.text.opacity(0.03))
    };
    gpui_component::input::GutterStyle::default()
        .with_gap(px(10.))
        .with_line_number_font_size(px(size))
        .with_line_number_color(p.muted.opacity(0.85))
        .with_active_line_number_color(p.text)
        .with_pane(gpui_component::input::GutterPane { body, rim, radius })
}
/// The chosen tool in a glass capsule: a pane of the accent.
pub fn on<E: Styled>(d: E, p: Palette) -> E {
    lit(d.bg(p.accent.opacity(0.13)), p)
}
/// Liquid glass: almost nothing but its edge. The face stays clear and the
/// light gathers just inside the rim, equally all round, as in a thick clear
/// lens. For quiet surfaces that hold something (a preview, a tray); controls
/// that are pressed keep the solid glass of `raised`.
pub fn clear<E: Styled>(d: E, p: Palette) -> E {
    let dark = p.text.l > 0.5;
    let inner = |color: Hsla, blur: f32| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: true,
    };
    let (face, rim, near, far) = if dark {
        (white(0.012), white(0.13), white(0.10), white(0.035))
    } else {
        (white(0.28), shade(0.10), white(0.90), shade(0.035))
    };
    d.bg(face).border_1().border_color(rim).shadow(soften(vec![inner(near, 4.), inner(far, 18.)], p.glass.strength))
}

/// What is selected in the files: a clear pane with only a breath of the
/// accent in it, softened toward grey, and its edge.
pub fn chosen_colors(p: Palette) -> (Hsla, Hsla) {
    let dark = p.text.l > 0.5;
    let mist = Hsla {
        s: p.accent.s * if dark { 0.5 } else { 0.55 },
        l: if dark { 0.76 } else { 0.42 },
        a: 1.,
        ..p.accent
    };
    if dark { (mist.opacity(0.115), mist.opacity(0.20)) } else { (mist.opacity(0.13), mist.opacity(0.24)) }
}
pub fn chosen<E: Styled>(d: E, p: Palette) -> E {
    let (fill, rim) = chosen_colors(p);
    let mut inside = if p.text.l > 0.5 {
        depth(white(0.05), white(0.03), shade(0.06))
    } else {
        depth(white(0.20), white(0.35), shade(0.02))
    };
    inside = soften(inside, p.glass.strength);
    inside.insert(0, ring(rim));
    d.bg(fill).shadow(inside)
}
/// A control that is on, over its own tint: the pane glows with the accent.
pub fn lit<E: Styled>(d: E, p: Palette) -> E {
    let mut inside = if p.text.l > 0.5 {
        let glow = Hsla { l: (p.accent.l + 0.12).min(0.94), ..p.accent };
        depth(glow.opacity(0.18), white(0.05), shade(0.10))
    } else {
        depth(p.accent.opacity(0.12), white(0.50), p.accent.opacity(0.04))
    };
    inside = soften(inside, p.glass.strength);
    inside.insert(0, ring(p.accent.opacity(if p.text.l > 0.5 { 0.14 } else { 0.20 })));
    d.shadow(inside)
}
/// The groove a progress or capacity bar runs in, and what fills it.
pub fn groove<E: Styled>(d: E, p: Palette) -> E {
    d.bg(p.text.opacity(0.09)).shadow(gpui_component::finish::groove(p.text))
}
pub fn filled<E: Styled>(d: E, color: Hsla, p: Palette) -> E {
    d.bg(color).shadow(gpui_component::finish::rim(p.text))
}
#[cfg(test)]
mod tests {
    use super::{Pane, pane};
    use crate::appearance::{PALETTES, apply_palette, contrast, surfaces};
    /// A selected file is easy to find and its name easy to read, in every
    /// palette, without shouting.
    #[test]
    fn a_selected_row_shows_and_reads_on_every_palette() {
        for named in PALETTES {
            for dark in [true, false] {
                let mut settings = crate::settings::Settings::default();
                apply_palette(&mut settings, named.id);
                let p = surfaces(&settings, dark, false);
                let row = p.pane.blend(super::chosen_colors(p).0);
                let shows = contrast(row, p.pane);
                assert!((1.12..1.8).contains(&shows), "{} dark {dark}: {shows:.2}", named.id);
                for text in [p.text, p.muted] {
                    let reads = contrast(text, row);
                    assert!(reads >= 4.5, "{} dark {dark}: {reads:.2}", named.id);
                }
            }
        }
    }
    /// Words on every button stay readable at rest, pointed at and pressed.
    #[test]
    fn button_words_are_readable_on_every_palette() {
        for named in PALETTES {
            for (dark, glass) in [(true, true), (true, false), (false, true), (false, false)] {
                let mut settings = crate::settings::Settings::default();
                apply_palette(&mut settings, named.id);
                let p = surfaces(&settings, dark, glass);
                for (name, kind) in [("main", Pane::Main), ("plain", Pane::Plain), ("danger", Pane::Danger)] {
                    let f = pane(kind, p);
                    for (state, body) in [("rest", f.body), ("hover", f.hover), ("press", f.press)] {
                        assert!(body.a > 0.999, "{} {name} {state} lets what is behind through", named.id);
                        let ratio = contrast(f.text, body);
                        assert!(ratio >= 4.5, "{} dark {dark} {name} {state}: {ratio:.2}", named.id);
                    }
                }
            }
        }
    }
}
