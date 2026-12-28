# Small pictures and primary down observations

## Choose which pictures must stay discrete

Existing constructors and paint calls still work. Shrinking now uses `Sampling::Area` on each shrinking axis. There is nothing to change for regular artwork, and no new filter at natural size or on an enlarged axis. For code grids, pixel art and other discrete content opt into the previous point lookup:

```rust
let code = Picture::rgba(width, height, rgba)?.sampling(Sampling::Nearest);
let mut grid = Surface::new(width, height, premultiplied)?.sampling(Sampling::Nearest);
grid.replace(width, height, next_frame); // retains the selection
```

An existing handle can set `picture.sampling = Sampling::Nearest`. The engine does not classify images. Nearest avoids intermediate colours; it cannot represent every module if the destination has too few pixels. Use whole physical pixels per module where possible.

Keep the original handles, not a freshly constructed image each frame. Successful `Surface::replace` calls always mean new pixels. Set `scene.sampling_cache_bytes = 4 * 1024 * 1024;` during each render to choose a smaller budget, or use zero to draw reductions without retaining them. A continuously changing physical size or pixel version can require a full source read on every frame.

## Observe a down, not activation

There is no full-window hit region to register. In the application's `Render` implementation:

```rust
fn observe_press(&mut self, _: Pointer, point: (f32, f32), time: Duration) -> bool {
    self.last_down = Some((point, time));
    std::mem::take(&mut self.chrome_visible) // request paint only if it changed
}
```

The host already routed the primary down. Return `false` if no paint is needed. Leave activation in `event` and raw contact ownership in `touch`. A wrapper implementing `Render` should forward the new hook; `Extend::with` already does. See [the scope of observation](../../decisions/0036-press-observation.md) and `examples/sampling.rs` for a window with no controls that switches filters on down.
