use crate::settings::{Appearance, Settings};
use gpui::*;
use std::sync::atomic::{AtomicBool, Ordering};
static SYSTEM_GLASS: AtomicBool = AtomicBool::new(false);
static HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);

fn sidebar_tint_strength(value: u8) -> f32 {
    (value.min(100) as f32 / 100.).powi(3)
}

#[cfg(test)]
mod tests {
    /// Intensity visibly colours the frame in every theme: grey at 0, the
    /// palette's colour at 100, more at each step.
    #[test]
    fn intensity_colours_the_frame_in_every_theme() {
        use gpui::Hsla;
        fn over(top: Hsla, under: gpui::Rgba) -> gpui::Rgba {
            let t = top.to_rgb();
            let a = top.a;
            gpui::Rgba {
                r: t.r * a + under.r * (1. - a),
                g: t.g * a + under.g * (1. - a),
                b: t.b * a + under.b * (1. - a),
                a: 1.,
            }
        }
        // Colourfulness in 0-255 levels: the spread between channels.
        let chroma = |c: gpui::Rgba| (c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b)) * 255.;
        let desktop = gpui::Rgba { r: 0.25, g: 0.25, b: 0.25, a: 1. };
        for named in super::PALETTES {
            for (dark, glass) in [(true, true), (true, false), (false, true), (false, false)] {
                let frame = |k: u8| {
                    let mut settings = crate::settings::Settings::default();
                    super::apply_palette(&mut settings, named.id);
                    settings.palette_intensity = k;
                    let p = super::surfaces(&settings, dark, glass);
                    chroma(over(p.chrome, over(p.canvas, desktop)))
                };
                let steps = [0, 25, 55, 80, 100].map(frame);
                assert!(
                    steps.windows(2).all(|w| w[1] >= w[0] - 0.5),
                    "{} dark={dark} glass={glass}: {steps:?}",
                    named.id
                );
                assert!(
                    // Frosted light themes let the desktop dilute this wash;
                    // the accent's light over it (`glass_layers`) adds the rest.
                    steps[4] - steps[0] >= if glass && !dark { 4. } else { 6. },
                    "{} dark={dark} glass={glass}: {steps:?}",
                    named.id
                );
            }
        }
    }

    /// Words on the frosted window read over a black and a white desktop, in
    /// light and dark, at every strength; a weaker effect shows less desktop.
    #[test]
    fn words_read_on_frost_and_the_effect_slider_makes_it_solid() {
        for named in super::PALETTES {
            for dark in [true, false] {
                let mut settings = crate::settings::Settings::default();
                super::apply_palette(&mut settings, named.id);
                let mut last = 0.;
                for strength in [100, 50, 0] {
                    settings.glass_strength = strength;
                    let p = super::surfaces(&settings, dark, true);
                    assert!(p.canvas.a >= last && p.pane.a >= 0.6, "{} {strength}", named.id);
                    last = p.canvas.a;
                    // Acrylic keeps the desktop's middle tones, not its extremes.
                    for l in [0.2, 0.8] {
                        let desktop = gpui::hsla(0., 0., l, 1.);
                        let frame = desktop.blend(p.canvas).blend(p.chrome);
                        let words = super::contrast(p.text, frame);
                        assert!(words >= 4.5, "{} dark {dark} {strength} over {l}: {words:.2}", named.id);
                        let words = super::contrast(p.text, frame.blend(p.pane));
                        assert!(words >= 7., "{} card dark {dark} {strength} over {l}: {words:.2}", named.id);
                    }
                }
            }
        }
    }

    #[test]
    fn sidebar_tint_is_gentle_monotonic_and_can_still_be_opaque() {
        assert_eq!(super::sidebar_tint_strength(0), 0.);
        assert!((super::sidebar_tint_strength(35) - 0.042875).abs() < 0.0001);
        assert_eq!(super::sidebar_tint_strength(100), 1.);
        assert_eq!(super::sidebar_tint_strength(255), 1.);
        assert!(
            (0..100)
                .all(|n| super::sidebar_tint_strength(n) <= super::sidebar_tint_strength(n + 1))
        );
    }

    #[test]
    fn every_tint_reads_at_three_to_one_on_its_theme_panes() {
        use gpui::{Hsla, rgb};
        let panes = |dark: bool| -> Vec<Hsla> {
            if dark {
                // Solid steps and a glass pane over a dark desktop.
                vec![0x0b0b0c, 0x0f1012, 0x131416, 0x1f2124]
            } else {
                vec![0xffffff, 0xf2f3f5, 0xeef2f7, 0xf8f0f2]
            }
            .into_iter()
            .map(|c| Hsla::from(rgb(c)))
            .collect()
        };
        for dark in [false, true] {
            let t = super::Tints::new(dark);
            for (name, tint) in [
                ("blue", t.blue),
                ("cyan", t.cyan),
                ("green", t.green),
                ("orange", t.orange),
                ("purple", t.purple),
                ("pink", t.pink),
                ("neutral", t.neutral),
            ] {
                for pane in panes(dark) {
                    let ratio = super::contrast(tint, pane);
                    assert!(ratio >= 3., "{name} on {pane:?} (dark {dark}): {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn families_are_full_and_every_accent_shows_on_its_own_window() {
        use gpui::{Hsla, rgb};
        assert_eq!(super::PALETTES.len(), super::FAMILIES.len() * 4);
        let ids: std::collections::HashSet<_> = super::PALETTES.iter().map(|named| named.id).collect();
        assert_eq!(ids.len(), super::PALETTES.len());
        for named in super::PALETTES {
            for (accent, under) in [
                (named.dark_accent, named.dark_surface),
                (named.light_accent, named.light_sidebar),
            ] {
                let ratio = super::contrast(Hsla::from(rgb(accent)), Hsla::from(rgb(under)));
                assert!(ratio >= 3., "{}: {ratio:.2}", named.id);
            }
        }
    }

    /// Storage's kinds are told apart in every palette, and stand off its window.
    #[test]
    fn storage_kinds_are_distinct_in_every_palette() {
        let lab = |c: gpui::Hsla| {
            let c = c.to_rgb();
            let [r, g, b] = [c.r, c.g, c.b].map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
            let l = (0.41222147 * r + 0.53633254 * g + 0.05144599 * b).cbrt();
            let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
            let s = (0.08830246 * r + 0.28171884 * g + 0.6299787 * b).cbrt();
            [
                0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
                1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
                0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
            ]
        };
        assert_eq!(super::KINDS.len(), super::PALETTES.len());
        for named in super::PALETTES {
            for dark in [true, false] {
                let kinds = super::kind_colors(named.id, dark).map(lab);
                for a in 0..kinds.len() {
                    for b in 0..a {
                        let apart = (0..3).map(|n| (kinds[a][n] - kinds[b][n]).powi(2)).sum::<f32>().sqrt();
                        let least = 0.14;
                        assert!(apart >= least, "{} dark={dark}: {a} and {b} are {apart:.3} apart", named.id);
                    }
                }
            }
        }
    }

    #[test]
    fn palettes_text_reads_and_presets_round_trip() {
        use gpui::{Hsla, rgb};
        for named in super::PALETTES {
            let dark = super::contrast(
                Hsla::from(rgb(named.dark_text)),
                Hsla::from(rgb(named.dark_surface)),
            );
            let light = super::contrast(
                Hsla::from(rgb(named.light_text)),
                Hsla::from(rgb(named.light_sidebar)),
            );
            assert!(
                dark >= 7. && light >= 7.,
                "{}: {dark:.1} / {light:.1}",
                named.id
            );
            let mut settings = crate::settings::Settings::default();
            super::apply_palette(&mut settings, named.id);
            assert!(
                settings.shell_lightness >= 4,
                "{}: never pure black",
                named.id
            );
            for preset in super::Preset::ALL {
                preset.apply(&mut settings);
                assert_eq!(super::Preset::current(&settings), Some(preset));
            }
            // Grain is an independent toggle: enabling it must not clear the
            // active Style preset, changing styles must not turn grain off,
            // and grain remains active on Solid as well as Glass presets.
            settings.grain = true;
            for preset in super::Preset::ALL {
                preset.apply(&mut settings);
                assert!(settings.grain, "switching style must preserve grain");
                assert!(
                    super::grain_enabled(&settings),
                    "grain must stay active on {preset:?}"
                );
                assert_eq!(super::Preset::current(&settings), Some(preset));
            }
            settings.grain = false;
            assert!(!super::grain_enabled(&settings));
        }
        assert_eq!(
            super::Preset::current(&crate::settings::Settings::default()),
            Some(super::Preset::Frost)
        );
    }

    #[test]
    fn every_syntax_role_reads_at_three_to_one_on_every_palette() {
        use gpui::{Hsla, hsla, rgb};
        for dark in [false, true] {
            let syntax = super::SyntaxPalette::from_tints(super::Tints::new(dark));
            let resolved = syntax.to_syntax_colors();
            let roles = [
                ("keyword", syntax.keyword),
                ("string", syntax.string),
                ("number", syntax.number),
                ("comment", syntax.comment),
                ("function", syntax.function),
                ("type", syntax.type_),
                ("constant", syntax.constant),
                ("punctuation", syntax.punctuation),
            ];
            for (role, expected) in roles {
                let got = resolved
                    .style(role)
                    .and_then(|s| s.color)
                    .unwrap_or_else(|| panic!("missing syntax role {role}"));
                assert!(
                    (got.h - expected.h).abs() < 1e-3
                        && (got.s - expected.s).abs() < 1e-3
                        && (got.l - expected.l).abs() < 1e-3,
                    "role {role} did not round-trip into SyntaxColors: got {got:?}, expected {expected:?}"
                );
            }
            for named in super::PALETTES {
                let backgrounds: Vec<(&str, Hsla)> = if dark {
                    let tint = Hsla::from(rgb(named.dark_surface));
                    let solid_chrome = hsla(tint.h, tint.s * 0.6, 0.075, 1.);
                    let solid_pane = hsla(tint.h, (tint.s * 1.2).min(0.45), 0.072, 1.);
                    vec![
                        ("dark_surface", tint),
                        ("solid_chrome", solid_chrome),
                        ("solid_pane", solid_pane),
                        ("glass_over_dark", Hsla::from(rgb(0x1f2124))),
                    ]
                } else {
                    let surface = Hsla::from(rgb(named.light_sidebar));
                    let chrome = Hsla {
                        l: surface.l - 0.015,
                        s: (surface.s * 1.4).min(1.),
                        ..surface
                    };
                    let pane = Hsla {
                        l: surface.l + (1. - surface.l) * 0.55,
                        ..surface
                    };
                    vec![
                        ("light_sidebar", surface),
                        ("light_chrome", chrome),
                        ("light_pane", pane),
                        ("white", Hsla::from(rgb(0xffffff))),
                    ]
                };
                for (role, color) in roles {
                    for (bg_name, bg) in &backgrounds {
                        let ratio = super::contrast(color, *bg);
                        assert!(
                            ratio >= 3.0,
                            "{role} on {} {bg_name} (dark={dark}): {ratio:.2}",
                            named.id
                        );
                    }
                }
            }
        }
    }
}

/// Refresh on settings/activation, never on an idle timer or each row render.
pub fn refresh_system_glass() -> bool {
    use windows_sys::Win32::{System::Registry::*, UI::WindowsAndMessaging::*};
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    let mut contrast = HighContrast {
        size: std::mem::size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: std::ptr::null_mut(),
    };
    let mut enabled = 1u32;
    let mut bytes = 4u32;
    unsafe {
        // SPI_GETHIGHCONTRAST; HCF_HIGHCONTRASTON. Fail closed if inaccessible.
        let contrast_read = SystemParametersInfoW(
            0x0042,
            contrast.size,
            (&mut contrast as *mut HighContrast).cast(),
            0,
        ) != 0;
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
                .as_ptr(),
            windows::core::w!("EnableTransparency").as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut enabled as *mut u32).cast(),
            &mut bytes,
        );
        let high_contrast = !contrast_read || contrast.flags & 1 != 0;
        HIGH_CONTRAST.store(high_contrast, Ordering::Relaxed);
        let allowed = !high_contrast && enabled != 0;
        SYSTEM_GLASS.swap(allowed, Ordering::Relaxed) != allowed
    }
}
pub fn glass_enabled(settings: &Settings, dark: bool) -> bool {
    let _ = dark;
    settings.glass && SYSTEM_GLASS.load(Ordering::Relaxed)
}
/// Tactile surface grain works over both Glass and Solid styles (and light
/// themes), staying off only when Windows High Contrast is active.
pub fn grain_enabled(settings: &Settings) -> bool {
    settings.grain && !HIGH_CONTRAST.load(Ordering::Relaxed)
}

fn shell_tint(settings: &Settings, opacity: f32) -> Hsla {
    hsla(
        settings.shell_hue.min(360) as f32 / 360.,
        settings.shell_saturation.min(100) as f32 / 100.,
        settings.shell_lightness.min(30) as f32 / 100.,
        opacity,
    )
}
#[derive(Clone, Copy)]
pub struct Palette {
    pub text: Hsla,
    pub muted: Hsla,
    pub canvas: Hsla,
    pub pane: Hsla,
    pub chrome: Hsla,
    pub sidebar: Hsla,
    pub stripe: Hsla,
    pub line: Hsla,
    pub hover: Hsla,
    pub accent: Hsla,
    pub selected_text: Hsla,
    pub sheet: Hsla,
    pub settings_card: Hsla,
    #[allow(dead_code)]
    pub control_selected: Hsla,
    /// The window's 1px edge: a highlight on glass, a line otherwise.
    pub edge: Hsla,
    /// Colour, used sparingly: kinds, places, chips, bars and badges.
    pub tints: Tints,
    /// The material of raised controls; see [`Glass`].
    pub glass: Glass,
}

/// Glass on the controls themselves, following the window's preset. Over a
/// see-through window (Clear, Frost) it is liquid: a clear body that
/// has a light rim all round and light gathered inside it. Over Solid it is solid glass:
/// an opaque body with the same even rim, so the look
/// holds without the desktop showing through. Light themes get a pale, frosted version.
#[derive(Clone, Copy)]
pub struct Glass {
    /// Off (the setting, or high contrast): controls keep flat fills.
    pub on: bool,
    pub dark: bool,
    /// The body, one even fill.
    pub body: Hsla,
    /// The 1px rim catching the light.
    pub rim: Hsla,
    /// How strongly light gathers inside raised glass, 0 to 1.
    pub lift: f32,
    /// How visible the glass is as a whole (Appearance > Glass effect), 0 to 1.
    pub strength: f32,
}

impl Glass {
    pub(crate) fn new(settings: &Settings, dark: bool, see_through: bool) -> Glass {
        let white = |a: f32| hsla(0., 0., 1., a);
        let black = |a: f32| hsla(0., 0., 0., a);
        let on = settings.glass_controls && !HIGH_CONTRAST.load(Ordering::Relaxed);
        let strength = glass_strength(settings);
        // A softer rim keeps enough of its line to show where a control ends.
        let rim = |c: Hsla| Hsla { a: c.a * (0.55 + 0.45 * strength), ..c };
        if !dark {
            // Frosted white over light surfaces.
            return Glass {
                on,
                dark,
                body: white(0.62),
                rim: rim(black(0.13)),
                lift: 0.45,
                strength,
            };
        }
        if !see_through {
            // Solid glass: opaque, in the frame's hue.
            let tint = shell_tint(settings, 1.);
            return Glass {
                on,
                dark,
                body: hsla(tint.h, (tint.s * 0.5).min(0.3), 0.145, 1.),
                rim: rim(white(0.10)),
                lift: 1.,
                strength,
            };
        }
        // Liquid: Clear is the clearest, Frost milkier; custom sliders land
        // between them by how opaque the window is.
        let frost = ((settings.glass_opacity as f32 - 40.) / 34.).clamp(0., 1.);
        Glass {
            on,
            dark,
            body: white(0.055 + 0.025 * frost),
            rim: rim(white(0.09 + 0.03 * frost)),
            lift: 1.,
            strength,
        }
    }
}

/// Six tints and a neutral, each at least 3:1 against the theme's panes
/// (tested below), after Monodrive's `theme.rs`. Colour is never the only
/// signal: every tinted thing also has a label or an icon shape.
#[derive(Clone, Copy)]
pub struct Tints {
    pub blue: Hsla,
    pub cyan: Hsla,
    pub green: Hsla,
    pub orange: Hsla,
    pub purple: Hsla,
    pub pink: Hsla,
    /// The Other category in Phase 9's storage bars.
    #[allow(dead_code)]
    pub neutral: Hsla,
}

impl Tints {
    pub fn new(dark: bool) -> Tints {
        let c = |light: u32, night: u32| Hsla::from(rgb(if dark { night } else { light }));
        Tints {
            blue: c(0x2563eb, 0x60a5fa),
            cyan: c(0x0e7490, 0x22d3ee),
            green: c(0x15803d, 0x4ade80),
            orange: c(0xc2620e, 0xf0954f),
            purple: c(0x8250df, 0xb18cf2),
            pink: c(0xc4307e, 0xf07ab0),
            neutral: c(0x6b7280, 0x9ca3af),
        }
    }
}

/// The eight syntax-highlighting roles, mapped directly from the active
/// palette's six tints and neutral so code previews, Quick Look, document
/// panes and the editor share identical, palette-matched colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntaxPalette {
    pub keyword: Hsla,
    pub string: Hsla,
    pub number: Hsla,
    pub comment: Hsla,
    pub function: Hsla,
    pub type_: Hsla,
    pub constant: Hsla,
    pub punctuation: Hsla,
}

impl SyntaxPalette {
    pub fn from_tints(t: Tints) -> Self {
        Self {
            keyword: t.purple,
            string: t.green,
            number: t.orange,
            comment: t.neutral,
            function: t.blue,
            type_: t.cyan,
            constant: t.pink,
            punctuation: t.neutral,
        }
    }

    pub fn from_palette(p: Palette) -> Self {
        Self::from_tints(p.tints)
    }

    pub fn style(self, role: &str) -> Option<HighlightStyle> {
        let color = match role {
            "keyword" | "preproc" | "label" | "title" => self.keyword,
            "string" | "string.escape" | "string.regex" | "string.special" => self.string,
            "number" => self.number,
            "comment" | "comment.doc" => {
                return Some(HighlightStyle {
                    color: Some(self.comment),
                    font_style: Some(gpui::FontStyle::Italic),
                    ..Default::default()
                });
            }
            "function" | "property" | "attribute" => self.function,
            "type" | "constructor" | "tag" | "tag.doctype" => self.type_,
            "constant" | "boolean" | "enum" | "variant" | "variable.special" => self.constant,
            "punctuation"
            | "punctuation.bracket"
            | "punctuation.delimiter"
            | "punctuation.list_marker"
            | "punctuation.special"
            | "operator" => self.punctuation,
            _ => return None,
        };
        Some(HighlightStyle {
            color: Some(color),
            ..Default::default()
        })
    }

    pub fn to_syntax_colors(self) -> gpui_component::highlighter::SyntaxColors {
        let entry = |c: Hsla| serde_json::json!({ "color": c });
        let italic = |c: Hsla| serde_json::json!({ "color": c, "font_style": "italic" });
        serde_json::from_value(serde_json::json!({
            "keyword": entry(self.keyword),
            "preproc": entry(self.keyword),
            "label": entry(self.keyword),
            "title": entry(self.keyword),
            "string": entry(self.string),
            "string.escape": entry(self.string),
            "string.regex": entry(self.string),
            "string.special": entry(self.string),
            "string.special.symbol": entry(self.constant),
            "number": entry(self.number),
            "comment": italic(self.comment),
            "comment.doc": italic(self.comment),
            "function": entry(self.function),
            "property": entry(self.function),
            "attribute": entry(self.function),
            "type": entry(self.type_),
            "constructor": entry(self.type_),
            "tag": entry(self.type_),
            "tag.doctype": entry(self.type_),
            "constant": entry(self.constant),
            "boolean": entry(self.constant),
            "enum": entry(self.constant),
            "variant": entry(self.constant),
            "variable.special": entry(self.constant),
            "punctuation": entry(self.punctuation),
            "punctuation.bracket": entry(self.punctuation),
            "punctuation.delimiter": entry(self.punctuation),
            "punctuation.list_marker": entry(self.punctuation),
            "punctuation.special": entry(self.punctuation),
            "operator": entry(self.punctuation),
        }))
        .expect("valid palette syntax colours")
    }
}

/// A named palette: the glass tint, the text and the accent, for each theme.
/// The colours are adapted from Monocode's workspace themes (MIT).
pub struct Named {
    pub id: &'static str,
    pub name: &'static str,
    pub dark_surface: u32,
    pub dark_text: u32,
    pub dark_accent: u32,
    pub light_sidebar: u32,
    pub light_text: u32,
    pub light_accent: u32,
}

/// Storage's colours for each palette, dark then light, in the order of
/// `seek_engine::live::storage::CATEGORIES`. Apps wears the palette's accent, the
/// others each have a hue of their own around it, and only Other is a grey.
/// Each set was searched for as a whole, so any two kinds are told apart, with
/// colour blindness too, and no yellow is dark enough to turn muddy.
#[rustfmt::skip]
const KINDS: &[(&str, [u32; 10], [u32; 10])] = &[
    ("graphite", [0x7d7bcf, 0x09b0d2, 0xb67b1c, 0xddda74, 0xb0beff, 0xfcaa98, 0xd377a1, 0x58e7d9, 0x3a9c64, 0x4d4d4d], [0x1767a6, 0x61aff2, 0xdd88c1, 0x8b4e5e, 0x7db96b, 0x8b75c9, 0xbc8124, 0x02948d, 0x546e03, 0xc4c4c4]),
    ("slate", [0x69efd3, 0xffc98f, 0x2f9d6a, 0xf894b4, 0x528ed6, 0xb66aa8, 0xb4791a, 0xa3bc5e, 0xa6bbfd, 0x4d4d4d], [0x4bb8a1, 0x566b86, 0xae769e, 0x4f91d7, 0x1f8c58, 0xed8b72, 0x9a5408, 0xa7972a, 0xba9df4, 0xc4c4c4]),
    ("stone", [0xc4b1ff, 0xf28b8f, 0xb8669d, 0x539954, 0xc5a53e, 0xc6e282, 0x57edf2, 0x5fb6c1, 0x6083d1, 0x4d4d4d], [0x67b1f6, 0x9b3f5d, 0xc0a63e, 0xb67ac4, 0xcb6d56, 0x288490, 0x546f02, 0x36b793, 0x6255a6, 0xc4c4c4]),
    ("sage", [0x899027, 0xa3b899, 0x9fa8ff, 0x06abc9, 0xd57875, 0xf9bcfb, 0x8677cc, 0x7aefc2, 0xfdcc6e, 0x4d4d4d], [0x984b04, 0x5f7a54, 0x1fb3af, 0x6354a5, 0xc198ed, 0xc27e2e, 0xa0b757, 0xae6a8f, 0x5b8ad5, 0xc4c4c4]),
    ("ember", [0x8874e1, 0xf08a4b, 0x7ef19b, 0x73dfff, 0xe689e4, 0xd0557e, 0x06bf7f, 0xffce3e, 0x1c95af, 0x4d4d4d], [0x0e66aa, 0xc75c1e, 0xeba200, 0xeb72a9, 0x57ce7a, 0x9f3276, 0x9473df, 0x2bb5fb, 0x288e60, 0xc4c4c4]),
    ("dune", [0x6f79e4, 0xd9b25c, 0x2aeefd, 0xfd90b2, 0xd56819, 0x58a572, 0xc35aa4, 0x98ee87, 0x86b3f4, 0x4d4d4d], [0x923a90, 0xa57d1e, 0x8988cf, 0x50cc7b, 0xd85d88, 0xeb93f3, 0x2e5fbf, 0xab3416, 0xf89d29, 0xc4c4c4]),
    ("cocoa", [0x5d9922, 0xc79a7b, 0x677ce5, 0xce5686, 0xffc436, 0xbea8ff, 0x7ae4ff, 0x00b0bd, 0x7de88d, 0x4d4d4d], [0x8584f2, 0x8a5a38, 0x73920e, 0xc9b911, 0xec92ef, 0x604fb8, 0x21b2b7, 0xef7f71, 0xb94d93, 0xc4c4c4]),
    ("cherry", [0x7b9201, 0xee6a62, 0xabea77, 0x7ae6fe, 0xf4a91d, 0xb65fb9, 0x1cbe9e, 0x2694ea, 0xcda5f9, 0x4d4d4d], [0x0d7754, 0xc2342f, 0xf67384, 0xd9ba14, 0xa07fed, 0x933b91, 0x958f2a, 0x3363c3, 0x02abb8, 0xc4c4c4]),
    ("harbor", [0xe7b9ff, 0x5b9cf2, 0xaa68bb, 0x93af22, 0xfdc939, 0x0ac5bc, 0xd55753, 0x7bf29d, 0xf99687, 0x4d4d4d], [0xa97dc4, 0x2f6fd0, 0xac3036, 0xa3761a, 0x26b093, 0xf4736c, 0x2dabfe, 0xc1b811, 0x893d9b, 0xc4c4c4]),
    ("midnight", [0x31d3fe, 0x8490f5, 0xf3a0bc, 0xd1557d, 0x35bc6f, 0xfac837, 0x71f3a4, 0xe18102, 0x0f97a9, 0x4d4d4d], [0x19754d, 0x4450c4, 0xd8b502, 0x25adc6, 0x59a73e, 0x9a3989, 0x947be9, 0xb4400d, 0xed709b, 0xc4c4c4]),
    ("glacier", [0x478dc5, 0x7cc7ee, 0xff8950, 0xc75b93, 0xaa7e34, 0xbb8efc, 0xfecd3e, 0x72f3a4, 0x10bd88, 0x4d4d4d], [0xa2375d, 0x1f7499, 0x4d96f5, 0xe9aa02, 0xea80c3, 0xde663f, 0x03d3fc, 0x9660c8, 0x6bd87f, 0xc4c4c4]),
    ("tidepool", [0x59f4b4, 0x3fc1b5, 0xad67b4, 0xe2da4a, 0x2889e2, 0xfba9fb, 0xf29b1c, 0x8e8e24, 0xed6c75, 0x4d4d4d], [0xbd66b8, 0x138a80, 0x4a8eee, 0x7ea211, 0xf98574, 0xe4b816, 0x5d599c, 0xee99fa, 0xae5a41, 0xc4c4c4]),
    ("moss", [0xec9314, 0x6fbf73, 0x6c7ae5, 0x03999d, 0xe3da49, 0xd1586e, 0x32bdfc, 0xea9bc1, 0x16f4dd, 0x4d4d4d], [0xf77796, 0x3d8a45, 0x00b4b7, 0x1a81d9, 0x7148b0, 0xa43360, 0x9f98f9, 0x82d670, 0xe4920d, 0xc4c4c4]),
    ("rosewood", [0xae7b2f, 0xe7798f, 0x86b73d, 0xab63c6, 0x7df19b, 0x91a2fc, 0x19afb3, 0x63dcfe, 0xfdce3e, 0x4d4d4d], [0xeeb015, 0xc0405c, 0x227702, 0x15a5a9, 0x7f43a3, 0x6f80eb, 0x6bd67c, 0xdc8ef2, 0x8f940d, 0xc4c4c4]),
    ("olive", [0x757de9, 0xb9bb5e, 0xe896f8, 0x0fb7ca, 0xda730a, 0x7ae5ff, 0xce5d95, 0x26a553, 0x7bf29d, 0x4d4d4d], [0xd45563, 0x71741f, 0x983684, 0x375ec0, 0x9dd159, 0x03b19b, 0x30a9fd, 0x9c7abf, 0xcf9101, 0xc4c4c4]),
    ("orchid", [0x0e9a94, 0xb57cf0, 0x81b7f4, 0xac9f0c, 0xfa9fb8, 0xcd635b, 0x84e788, 0x04f0fe, 0xfec738, 0x4d4d4d], [0x5ed07a, 0x8048c8, 0x4e9322, 0xefa610, 0xe86770, 0x2089b4, 0xa5316a, 0xc686ef, 0x8a560c, 0xc4c4c4]),
];

/// The colours of the kinds of file in Storage under `palette`.
pub fn kind_colors(palette: &str, dark: bool) -> [Hsla; 10] {
    let id = named(palette).id;
    let (_, night, day) = KINDS.iter().find(|(own, ..)| *own == id).unwrap_or(&KINDS[0]);
    if dark { night } else { day }.map(|color| Hsla::from(rgb(color)))
}

/// The families the palettes are shown in, four to each, in `PALETTES` order.
pub const FAMILIES: [&str; 4] = ["Quiet", "Warm", "Cool", "Garden"];

#[rustfmt::skip]
pub const PALETTES: &[Named] = &[
    // Quiet
    Named { id: "graphite", name: "Graphite", dark_surface: 0x121418, dark_text: 0xf3f4f6, dark_accent: 0x909090, light_sidebar: 0xf2f3f5, light_text: 0x1f2024, light_accent: 0x6b6f76 },
    Named { id: "slate", name: "Slate", dark_surface: 0x0d1219, dark_text: 0xdfe5ec, dark_accent: 0x8fa3bd, light_sidebar: 0xeff2f6, light_text: 0x1d2630, light_accent: 0x566b86 },
    Named { id: "stone", name: "Stone", dark_surface: 0x14110d, dark_text: 0xe8e4de, dark_accent: 0xc2b19c, light_sidebar: 0xf5f2ed, light_text: 0x2a251f, light_accent: 0x7d6a54 },
    Named { id: "sage", name: "Sage", dark_surface: 0x0f140d, dark_text: 0xe0e5dc, dark_accent: 0xa3b899, light_sidebar: 0xf1f4ee, light_text: 0x222a1e, light_accent: 0x5f7a54 },
    // Warm
    Named { id: "ember", name: "Ember", dark_surface: 0x120e0c, dark_text: 0xecdfd6, dark_accent: 0xf08a4b, light_sidebar: 0xf7f2ee, light_text: 0x2d211b, light_accent: 0xc75c1e },
    Named { id: "dune", name: "Dune", dark_surface: 0x13110d, dark_text: 0xebe3d2, dark_accent: 0xd9b25c, light_sidebar: 0xf6f1e7, light_text: 0x2e2819, light_accent: 0xa57d1e },
    Named { id: "cocoa", name: "Cocoa", dark_surface: 0x150f0b, dark_text: 0xeae0d9, dark_accent: 0xc79a7b, light_sidebar: 0xf6f0eb, light_text: 0x2c211a, light_accent: 0x8a5a38 },
    Named { id: "cherry", name: "Cherry", dark_surface: 0x160d0c, dark_text: 0xf0dfdc, dark_accent: 0xee6a62, light_sidebar: 0xf9f0ee, light_text: 0x311d1b, light_accent: 0xc2342f },
    // Cool
    Named { id: "harbor", name: "Harbor", dark_surface: 0x0b1018, dark_text: 0xdbe4f0, dark_accent: 0x5b9cf2, light_sidebar: 0xeef2f7, light_text: 0x1b2533, light_accent: 0x2f6fd0 },
    Named { id: "midnight", name: "Midnight", dark_surface: 0x0d0e1a, dark_text: 0xdfe1f2, dark_accent: 0x8490f5, light_sidebar: 0xf0f1f9, light_text: 0x1d1f38, light_accent: 0x4450c4 },
    Named { id: "glacier", name: "Glacier", dark_surface: 0x0a1218, dark_text: 0xd9e7ef, dark_accent: 0x7cc7ee, light_sidebar: 0xecf4f9, light_text: 0x14283a, light_accent: 0x1f7499 },
    Named { id: "tidepool", name: "Tidepool", dark_surface: 0x0a1213, dark_text: 0xd8e8e8, dark_accent: 0x3fc1b5, light_sidebar: 0xedf5f5, light_text: 0x162a2b, light_accent: 0x138a80 },
    // Garden
    Named { id: "moss", name: "Moss", dark_surface: 0x0d110e, dark_text: 0xdde5dc, dark_accent: 0x6fbf73, light_sidebar: 0xf1f4ee, light_text: 0x1f2a20, light_accent: 0x3d8a45 },
    Named { id: "rosewood", name: "Rosewood", dark_surface: 0x140e10, dark_text: 0xefdfe3, dark_accent: 0xe7798f, light_sidebar: 0xf8f0f2, light_text: 0x2f1f24, light_accent: 0xc0405c },
    Named { id: "olive", name: "Olive", dark_surface: 0x11120b, dark_text: 0xe5e6d6, dark_accent: 0xb9bb5e, light_sidebar: 0xf4f5ea, light_text: 0x27281a, light_accent: 0x71741f },
    Named { id: "orchid", name: "Orchid", dark_surface: 0x110d16, dark_text: 0xe6def0, dark_accent: 0xb57cf0, light_sidebar: 0xf4f0f8, light_text: 0x261e33, light_accent: 0x8048c8 },
];

pub fn named(id: &str) -> &'static Named {
    PALETTES.iter().find(|p| p.id == id).unwrap_or(&PALETTES[0])
}

/// Choosing a palette moves the tint to the palette's own surface colour
/// (hue, saturation and darkness), as Monodrive does, and sets the text and
/// the accent. How see-through the glass is stays with the preset.
pub fn apply_palette(settings: &mut Settings, id: &str) {
    let named = named(id);
    settings.palette = named.id.into();
    (settings.shell_hue, settings.shell_saturation, settings.shell_lightness) = palette_tint(named);
}
/// A palette's glass colour: hue, saturation and lightness as settings keep them.
pub fn palette_tint(named: &Named) -> (u16, u8, u8) {
    let tint = Hsla::from(rgb(named.dark_surface));
    (
        (tint.h * 360.).round() as u16 % 360,
        ((tint.s * 100.).round() as u8).min(100),
        ((tint.l * 100.).round() as u8).clamp(4, 30),
    )
}

/// The glass presets. Each keeps the palette's hue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Clear,
    Frost,
    Solid,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Clear, Preset::Frost, Preset::Solid];
    pub fn label(self) -> &'static str {
        match self {
            Preset::Clear => "Clear",
            Preset::Frost => "Frost",
            Preset::Solid => "Solid",
        }
    }
    /// (window opacity, sidebar opacity). The tint's colour belongs to the
    /// palette and grain is an independent surface toggle, so presets never
    /// overwrite either.
    fn values(self) -> (u8, u8) {
        match self {
            Preset::Clear => (40, 25),
            Preset::Frost => (62, 40),
            Preset::Solid => (100, 0),
        }
    }
    pub fn apply(self, settings: &mut Settings) {
        settings.glass = self != Preset::Solid;
        if self != Preset::Solid {
            let (opacity, sidebar) = self.values();
            settings.glass_opacity = opacity;
            settings.sidebar_opacity = sidebar;
        }
    }
    /// The preset the settings match, if any.
    pub fn current(settings: &Settings) -> Option<Preset> {
        if !settings.glass {
            return Some(Preset::Solid);
        }
        let now = (settings.glass_opacity, settings.sidebar_opacity);
        Preset::ALL
            .into_iter()
            .find(|p| *p != Preset::Solid && p.values() == now)
    }
}

/// WCAG contrast ratio between two opaque colours (the tint and palette tests).
#[cfg_attr(not(test), allow(dead_code))]
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let luminance = |c: Hsla| {
        let c = c.to_rgb();
        let f = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    };
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Highest combined opacity of the window tint and the sidebar's: glass
/// stays glass, however the sliders are set.
const GLASS_CAP: f32 = 0.92;
/// The Glass effect slider, 0 to 1.
fn glass_strength(settings: &Settings) -> f32 {
    settings.glass_strength.min(100) as f32 / 100.
}
/// Replaced by `palette` once the surfaces are known.
const GLASS_PLACEHOLDER: Glass = Glass {
    on: false,
    dark: true,
    body: Hsla { h: 0., s: 0., l: 0., a: 0. },
    rim: Hsla { h: 0., s: 0., l: 0., a: 0. },
    lift: 0.,
    strength: 1.,
};

pub fn palette(settings: &Settings, cx: &App) -> Palette {
    let mut palette = base_palette(settings, cx);
    let dark = palette.text.l > 0.5;
    palette.glass = Glass::new(settings, dark, glass_enabled(settings, dark));
    palette
}
fn base_palette(settings: &Settings, cx: &App) -> Palette {
    let dark = gpui_component::Theme::global(cx).mode.is_dark();
    surfaces(settings, dark, glass_enabled(settings, dark))
}
/// The theme's surfaces for these settings, dark or light, over glass or not.
pub(crate) fn surfaces(settings: &Settings, dark: bool, glass: bool) -> Palette {
    let color = |value| Hsla::from(rgb(value));
    let named = named(&settings.palette);
    // The palette owns the accent, one for each theme.
    let accent = if dark {
        named.dark_accent
    } else {
        named.light_accent
    };
    let r = ((accent >> 16) & 255) as f32 / 255.;
    let g = ((accent >> 8) & 255) as f32 / 255.;
    let b = (accent & 255) as f32 / 255.;
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    let tint = shell_tint(settings, 1.);
    // How strongly the palette colours the frame, 0 to 1 (Appearance > Intensity).
    let k = settings.palette_intensity.min(100) as f32 / 100.;
    // The Glass effect slider turns see-through surfaces solid as it falls;
    // even at 0 a breath of the desktop is left, so it is still glass.
    let strength = glass_strength(settings);
    let seen = |a: f32| 0.96 + (a - 0.96) * strength;
    if dark {
        let text = color(named.dark_text);
        // Intensity is how much colour the frame takes: near grey at 0, the
        // palette's colour well saturated at 100.
        let chroma = (tint.s * (0.15 + 2.35 * k)).min(0.6);
        // Hue-aware solid steps for when glass is off: never pure black.
        let solid = |l: f32| hsla(tint.h, chroma * 0.8, l + 0.012 * k, 1.);
        // The frame's colour; the file list takes a faint share of it so the
        // step from sidebar to list is gentle, not abrupt.
        let frame = Hsla {
            s: chroma,
            l: (tint.l + 0.04 + 0.06 * k).min(0.2),
            ..tint
        };
        let soft = glass && settings.blur == crate::settings::Blur::Soft;
        let raw_window = (settings.glass_opacity.min(100) as f32 / 100.).min(0.85);
        // Windows 11 Dark Mica already applies its own atmospheric dark tint
        // over the desktop wallpaper. At Clear (<=40%) leave the canvas fully
        // unobstructed (0.0 alpha) so Mica stays as translucent and soft as
        // possible, then ramp palette tint gently up for Frost/custom.
        let window = if soft {
            ((raw_window - 0.40).max(0.) / 0.45) * 0.22
        } else {
            raw_window
        };
        let side = (sidebar_tint_strength(settings.sidebar_opacity) * 0.6)
            .min((GLASS_CAP - raw_window) / (1. - raw_window))
            .max(0.);
        Palette {
            text,
            muted: hsla(text.h, text.s * 0.3, text.l * 0.66, 1.),
            canvas: if glass {
                Hsla { a: seen(if soft { window } else { window * 0.8 }), ..tint }
            } else {
                solid(0.045)
            },
            // What you read floats as one card on the frosted window: denser
            // and calmer than the frame round it, with a light share of the
            // palette's colour so the two belong together.
            pane: if glass && settings.main_pane_glass {
                Hsla {
                    h: frame.h,
                    s: (chroma * 0.8).min(0.42),
                    l: tint.l * 0.6 + 0.015 + 0.02 * k,
                    a: seen(if soft { 0.42 } else { 0.62 }),
                }
            } else if glass {
                Hsla {
                    h: frame.h,
                    s: (chroma * 0.8).min(0.42),
                    l: tint.l * 0.7 + 0.02 + 0.025 * k,
                    a: 0.94,
                }
            } else {
                hsla(tint.h, (chroma * 0.75).min(0.45), 0.06 + 0.012 * k, 1.)
            },
            // The frame (toolbar, tabs, status bar) and the sidebar carry the
            // palette's colour, a step lighter than the window tint so the
            // hue reads; the file list stays clear.
            chrome: if glass {
                Hsla {
                    a: if soft { 0.04 * k } else { 0.1 + 0.24 * k },
                    ..frame
                }
            } else {
                solid(0.075)
            },
            sidebar: if glass {
                Hsla {
                    s: (chroma * 1.15).min(0.65),
                    l: (tint.l + 0.04 + 0.07 * k).min(0.22),
                    a: if soft {
                        (side * 0.25).max(0.06 * k)
                    } else {
                        side.max(0.2 + 0.3 * k)
                    },
                    ..tint
                }
            } else {
                solid(0.038)
            },
            stripe: if glass {
                Hsla::from(rgba(0))
            } else {
                Hsla::from(rgba(0xffffff05))
            },
            line: Hsla::from(rgba(0xffffff14)),
            hover: Hsla::from(rgba(0xffffff10)),
            accent: color(accent),
            selected_text: color(if lum > 0.179 { 0x000000 } else { 0xffffff }),
            // Settings is glass like the window: the blurred desktop shows
            // through a light tint, enough to keep text easy to read.
            sheet: if glass {
                Hsla {
                    a: if soft { 0.02 } else { 0.3 },
                    ..tint
                }
            } else {
                solid(0.07)
            },
            settings_card: if glass {
                Hsla::from(rgba(0xffffff09))
            } else {
                Hsla::from(rgba(0xffffff08))
            },
            control_selected: Hsla::from(rgba(0xffffff2e)),
            edge: Hsla::from(rgba(if glass { 0xffffff1c } else { 0xffffff14 })),
            tints: Tints::new(true),
            glass: GLASS_PLACEHOLDER,
        }
    } else {
        let text = color(named.light_text);
        // Light themes take the palette's colour: the window is its surface
        // (frosted over glass, so the desktop warms it), and the card of
        // files a nearly white wash of it.
        // Lower intensity moves the palette's surface toward neutral.
        let surface = {
            let raw = color(named.light_sidebar);
            Hsla {
                s: raw.s * (0.1 + 1.1 * k).min(1.),
                ..raw
            }
        };
        let wash = |toward_white: f32| Hsla {
            l: surface.l + (1. - surface.l) * toward_white,
            ..surface
        };
        Palette {
            text,
            muted: hsla(text.h, text.s * 0.3, text.l + (1. - text.l) * 0.22, 1.),
            // The frame (toolbar, tabs, status bar) shares the sidebar's
            // colour; the file list is a pale wash of it, never plain white.
            canvas: Hsla {
                l: surface.l - 0.03 * k,
                // The desktop dilutes the frost, so it carries more colour.
                s: (surface.s * if glass { 1.8 } else { 1.6 }).min(1.),
                a: if glass {
                    seen(0.50 + 0.34 * settings.glass_opacity.min(100) as f32 / 100.)
                } else {
                    1.
                },
                ..surface
            },
            pane: if glass {
                Hsla { a: seen(if settings.main_pane_glass { 0.80 } else { 0.95 }), ..wash(0.78) }
            } else {
                wash(0.55 + 0.3 * (1. - k))
            },
            chrome: Hsla {
                l: surface.l - 0.03 * k,
                s: (surface.s * 1.6).min(1.),
                a: if glass { 0.12 } else { 1. },
                ..surface
            },
            // Deep enough that each palette reads as its own colour.
            sidebar: Hsla {
                l: surface.l - 0.03 * k,
                s: (surface.s * 1.6).min(1.),
                a: if glass { 0.30 } else { 1. },
                ..surface
            },
            stripe: Hsla::from(rgba(0x00000005)),
            line: Hsla { a: 0.1, ..text },
            hover: Hsla { a: 0.06, ..text },
            accent: color(accent),
            selected_text: color(if lum > 0.179 { 0x000000 } else { 0xffffff }),
            sheet: if glass { Hsla { a: 0.3, ..wash(0.6) } } else { wash(0.6) },
            settings_card: Hsla::from(rgba(0xffffff90)),
            control_selected: Hsla::from(rgba(0x00000018)),
            edge: Hsla::from(rgba(0x00000014)),
            tints: Tints::new(false),
            glass: GLASS_PLACEHOLDER,
        }
    }
}
pub fn apply(settings: &Settings, window: Option<&mut Window>, cx: &mut App) {
    refresh_system_glass();
    let mode = match settings.theme {
        Appearance::System => gpui_component::ThemeMode::from(
            window
                .as_ref()
                .map_or_else(|| cx.window_appearance(), |w| w.appearance()),
        ),
        Appearance::Light => gpui_component::ThemeMode::Light,
        Appearance::Dark => gpui_component::ThemeMode::Dark,
    };
    gpui_component::Theme::change(mode, None, cx);
    crate::shell_menu::set_dark(mode.is_dark());
    let p = palette(settings, cx);
    crate::icons::color_folders(p.accent, mode.is_dark());
    gpui_component::Theme::update(cx, |t| {
        t.font_family = crate::tokens::FONT_UI.into();
        t.font_size = px(13.);
        t.radius = px(8.);
        t.radius_lg = px(14.);
        t.focus_ring = false;
        t.tokens.background = Hsla::from(rgba(0x00000000)).into();
        t.colors.background = rgba(0).into();
        t.colors.foreground = p.text;
        t.colors.muted_foreground = p.muted;
        t.colors.border = p.line;
        t.colors.primary = p.accent;
        t.colors.primary_foreground = p.selected_text;
        t.colors.button_primary = p.accent;
        t.colors.button_primary_foreground = p.selected_text;
        t.colors.button_primary_hover = p.accent;
        t.colors.button_primary_active = p.accent;
        t.colors.ring = p.muted.opacity(0.45);
        // Column headers sit on the pane's own surface (glass shows through),
        // set apart by their divider, not a darker band of frame colour.
        t.colors.table_head = rgba(0).into();
        t.colors.table = rgba(0).into();
        t.colors.table_head_foreground = p.muted;
        t.colors.table_even = p.stripe;
        t.colors.table_active = rgba(0).into();
        t.colors.table_hover = p.hover;
        t.colors.table_row_border = Hsla::from(rgba(0x00000000));
        t.colors.input = p.line;
        t.colors.secondary = p.hover;
        t.colors.secondary_foreground = p.text;
        t.colors.accent_foreground = p.text;
        t.colors.secondary_hover = p.hover;
        // Menus and popovers sit over busy file lists, so their surface is
        // opaque even with glass on and tinted from the active palette so
        // Jump, dialogs, and menus always harmonize with the window.
        let popover = modal_surface(p);
        // Lit from above, as the toolbar's panes are.
        t.tokens.popover = gpui_component::ThemeToken::new(popover, linear_gradient(
            180.,
            linear_color_stop(popover.blend(hsla(0., 0., 1., if p.text.l > 0.5 { 0.045 } else { 0.6 })), 0.),
            linear_color_stop(popover, 1.),
        ));
        t.colors.popover = popover;
        t.colors.popover_foreground = p.text;
        t.colors.caret = p.accent;
        t.colors.selection = p.accent.opacity(0.32);
        t.tokens.selection = p.accent.opacity(0.32).into();
        let mut highlight = (*t.highlight_theme).clone();
        highlight.style.syntax = SyntaxPalette::from_palette(p).to_syntax_colors();
        // A subtle, airy gutter for line numbers so it stays distinct without
        // reading as a heavy dark band.
        highlight.style.editor_gutter_background = Some(Hsla::from(if mode.is_dark() {
            rgba(0x0000000b)
        } else {
            rgba(0x00000005)
        }));
        highlight.style.editor_line_number = Some(p.muted.opacity(0.6));
        t.highlight_theme = std::sync::Arc::new(highlight);
        t.colors.list = rgba(0).into();
        t.colors.list_even = p.stripe;
        t.tokens.table_even = Hsla::from(rgba(0)).into();
        t.tokens.table_active = Hsla::from(rgba(0)).into();
        t.tokens.table_head = Hsla::from(rgba(0)).into();
        t.tokens.table = Hsla::from(rgba(0)).into();
        t.tokens.table_even = Hsla::from(rgba(0)).into();
        // Rows draw their own inset hover; the table adds none.
        t.tokens.table_hover = Hsla::from(rgba(0)).into();
        // Menu hover/selection is a quiet tint, even for graphite and very
        // light custom accents. Keep opaque color for explicit primary actions.
        // Menu and list highlights are neutral, so menus look the same with
        // any accent; the accent marks selection and primary actions.
        t.tokens.accent = p.text.opacity(0.08).into();
        t.tokens.accent_foreground = p.text.into();
        t.tokens.button_primary = p.accent.into();
    });
    // Overlay scrollbars: visible while scrolling or hovered, then a finite
    // fade (no frames are requested once it ends). A thin, soft thumb in the
    // text colour, so it belongs to either theme.
    let thumb = p.text.opacity(0.22);
    let thumb_hover = p.text.opacity(0.38);
    let motion_on = crate::motion::enabled();
    gpui_base::Theme::global_mut(cx).scrollbar = gpui_base::ScrollbarTheme::new()
        .with_mode(gpui_base::ScrollbarMode::Scrolling)
        .with_motion(
            gpui_base::ScrollbarMotion::default()
                .with_idle(crate::motion::SCROLLBAR_IDLE)
                .with_enter(if motion_on {
                    crate::motion::STATE
                } else {
                    std::time::Duration::ZERO
                })
                .with_exit(if motion_on {
                    crate::motion::EXIT
                } else {
                    std::time::Duration::ZERO
                }),
        )
        .with_styles(
            gpui_base::ScrollbarStyles::default()
                .track(|s| {
                    s.width(px(10.))
                        .bg(transparent_black())
                        .border_color(transparent_black())
                })
                .thumb(move |s| {
                    s.width(px(4.))
                        .inset(px(3.))
                        .radius(px(2.))
                        .bg(thumb)
                        .min_length(px(28.))
                })
                .thumb_hover(move |s| s.width(px(6.)).radius(px(3.)).bg(thumb_hover))
                .thumb_active(move |s| s.width(px(6.)).radius(px(3.)).bg(thumb_hover)),
        );
    if let Some(w) = window {
        let glass = glass_enabled(settings, mode.is_dark());
        let target = if glass {
            match settings.blur {
                crate::settings::Blur::Strong => WindowBackgroundAppearance::Blurred,
                crate::settings::Blur::Soft => WindowBackgroundAppearance::MicaBackdrop,
            }
        } else {
            WindowBackgroundAppearance::Opaque
        };
        crate::instance::apply_backdrop(w, glass, mode.is_dark());
        // Apply the DWM backdrop change at the start of the next frame so it
        // commits in the same vsync as the updated Palette alpha (preventing
        // a 1-frame bright/dark flash when toggling Strong <-> Soft).
        w.on_next_frame(move |w, _| {
            w.set_background_appearance(target);
        });
        w.refresh();
    }
}

// Task dialogs need a stable reading surface above the acrylic workspace.
/// The command palette's and dialogs' surface: opaque for reading, with a
/// faint share of the palette's colour (more at higher Intensity) so pop-ups
/// belong with the window.
pub fn modal_surface(p: Palette) -> Hsla {
    // The frame's alpha over glass grows with Intensity (0.28 at full).
    let strength = if p.chrome.a < 1. {
        (p.chrome.a / 0.28).clamp(0., 1.)
    } else {
        1.
    };
    let (h, base_s) = if p.chrome.s > 0.05 {
        (p.chrome.h, p.chrome.s)
    } else if p.accent.s > 0.05 {
        (p.accent.h, p.accent.s * 0.7)
    } else {
        (0., 0.)
    };
    let s = (base_s * 0.28 * strength).min(0.18);
    if p.text.l > 0.5 {
        hsla(h, s, 0.106 + 0.012 * strength, 1.)
    } else {
        hsla(h, s * 0.7, 0.973 - 0.01 * strength, 1.)
    }
}
/// The hairline round everything that floats: even on every side.
pub fn float_edge(p: Palette) -> Hsla {
    p.text.opacity(if p.text.l > 0.5 { 0.11 } else { 0.12 })
}
