//! Design tokens: the one place for type, radii and sizes. Views use these
//! instead of inventing their own values, so every surface matches.
//! Colours live in crate::appearance; motion in crate::motion.
// Views adopt these one surface at a time; unused ones are not dead design.
#![allow(dead_code)]
use gpui::{Pixels, px};

/// Interface text.
pub const FONT_UI: &str = "Geist";
/// Keys, sizes, dates, paths and code.
pub const FONT_MONO: &str = "Geist Mono";

/// Rows in lists, menus, the sidebar; every highlight behind content.
pub const RADIUS_ROW: Pixels = px(7.);
/// Controls: buttons, fields, segmented controls.
pub const RADIUS_CONTROL: Pixels = px(8.);
/// Floating and grouped surfaces: menus, popovers, sheets, cards, toasts.
pub const RADIUS_CARD: Pixels = px(12.);
/// Thumbnails and swatches.
pub const RADIUS_THUMB: Pixels = px(4.);

/// Captions, column headers, key caps.
pub const TEXT_CAPTION: Pixels = px(11.);
/// Secondary text and metadata.
pub const TEXT_SMALL: Pixels = px(12.);
/// Body and rows.
pub const TEXT_BODY: Pixels = px(13.);
/// Sheet and panel titles.
pub const TEXT_TITLE: Pixels = px(15.);
/// Page titles (Settings).
pub const TEXT_PAGE: Pixels = px(20.);

/// Menu and picker rows.
pub const MENU_ROW: Pixels = px(30.);
/// Buttons in sheets and toolbars: 28 px, or the hair more that puts their
/// words exactly in the middle at this scale.
pub fn button_height() -> Pixels {
    px(even_device_height(28.))
}
/// Text fields.
pub const FIELD_HEIGHT: Pixels = px(32.);
/// Padding inside floating surfaces.
pub const FLOAT_PADDING: Pixels = px(5.);

thread_local! {
    static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) };
}
/// The window's scale (device pixels per pixel), set each frame.
pub fn set_scale(scale: f32) {
    SCALE.with(|s| s.set(scale));
}
/// `height` grown, by under a device pixel, to an even number of device
/// pixels: text, whose capitals cover an even number of rows at the usual
/// scales, can then sit exactly in its middle.
pub fn even_device_height(height: f32) -> f32 {
    let scale = SCALE.with(|s| s.get()).max(0.5);
    let rows = (height * scale).round() as i64;
    if rows % 2 == 0 { height } else { (rows + 1) as f32 / scale }
}
