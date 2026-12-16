# Seek's Windows backend changes

Baseline: `gpui_platform_windows` 0.3.0 from crates.io (zed-industries/gpui,
2026-12-09), Apache-2.0, license kept. The workspace selects it through
`[patch.crates-io]`, together with `vendor/gpui-renderer-d3d11`. The changes
are marked `Seek:` in the source.

- **Idle vsync** (`frame_demand.rs`, `platform.rs`, `window.rs`, `events.rs`):
  - The vsync thread parks while no window wants a frame.
  - Windows wake it through GPUI's `frame_waker` and `schedule_frame` hooks.
  - Only windows that asked for a frame are invalidated.
  - Deferred draws, touchpad gestures and their inertia re-arm the demand.
- **Hidden until the first frame**:
  - A new window is placed while hidden, drawn once and only then shown.
  - Activation is deferred until it is shown.
  - Saved-maximized windows show maximized in one step.
- **Glass**:
  - One DWM system backdrop, extended over the whole client area.
  - Fallbacks run acrylic → Mica → opaque, and the backdrop reported is the
    one that actually applied.
  - Switching between glass kinds doesn't re-extend the frame (that caused a
    flash).
  - The material stays active while visible.
  - No GDI background erasure.
  - The resized scene is presented before WM_SIZE returns.
  - A 1 px top frame strip keeps Windows' border all the way round.
- **Reveal gate**:
  - A glass window shown for the first time, or restored from the taskbar,
    stays cloaked until a fresh frame is presented (3 s fallback).
  - Native minimize/restore animations stay on.
- **Fonts**: a missed font lookup refreshes the system font collection at most
  once every 10 s, and not within 10 s of start-up. The refresh takes about
  0.5 s.
- **Cursors**: OpenHand and ClosedHand map to the native hand.
- **DirectX prewarm**: `WindowsPlatform::new` starts creating the D3D11
  devices on another thread (see the renderer crate).
- **`seek-bench` feature**: start-up milestones, input receipt and present
  timestamps for Seek's benchmarks. It records no text or coordinates. Normal
  builds don't compile it.

When built on its own, the manifest's `[patch.crates-io]` uses the vendored
renderer.
