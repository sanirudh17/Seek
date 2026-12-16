# Seek's D3D11 renderer changes

Baseline: `gpui_renderer_d3d11` 0.3.0 from crates.io, Apache-2.0, license kept.

- `D3D11Session::prewarm` creates the D3D11 devices on a background thread
  while the platform starts. Loading the GPU driver takes about 70–100 ms.
  `D3D11Session::new` takes the prewarmed devices, or creates them if the
  prewarm failed.
- `D3D11Renderer::has_presented_frame` lets the Windows backend reveal a
  window only once a frame has reached the screen.
