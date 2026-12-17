# xen-meter

Measures what the frames of a XEN run cost: the time from the moment the host starts composing a frame to the moment its draw attempt returns. It is a companion (`xen::Extension`), so the application forwards nothing to it.

```rust,ignore
use xen::Extend;

let meter = xen_meter::Meter::new();
let readings = meter.readings();
xen::run("Demo", app.with(meter))?;
// Anywhere, on any thread:
let now = readings.reading(); // frames, last, mean, median, p95, worst
```

To see it, give the meter a painter. It runs after the application composed the frame, with the scene, the scene bounds and the readings; `bars` is one ready painter whose place, measure and colours are all arguments.

```rust,ignore
let meter = xen_meter::Meter::new().painted(|scene, bounds, readings| {
    let strip = xen::Rect::new(bounds.x + 8., bounds.y + 8., 240., 32.);
    xen_meter::bars(scene, strip, readings, std::time::Duration::from_millis(8), 0x39d353, 0xf85149);
});
```

## What it measures, and what it does not

- One sample per draw attempt, taken on the event-loop thread: composing the scene, preparing and rasterizing it, and handing it to the presenter.
- Not the time the display took to show the frame, and not the time between frames: an idle application draws no frames and adds no samples.
- The last 240 frames are remembered unless `Meter::window` says otherwise; `frames` counts every frame of the run.

## License

Apache-2.0. See `LICENSE-APACHE` and `NOTICE`.
