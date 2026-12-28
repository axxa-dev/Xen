#[cfg(target_os = "android")]
#[path = "../../../kit/examples/motion/tracks.rs"]
mod tracks;
#[cfg(all(feature = "gl", feature = "vulkan"))]
compile_error!("Select exactly one GPU backend or neither for software");

#[cfg(target_os = "android")]
enum Reversal {
    Idle,
    Outbound {
        start: std::time::Instant,
        signaled: bool,
    },
    Returning {
        frames: u8,
    },
}

// Measure the actual Squeeze rectangle, including easing and deformation. The
// two rest centers are at one quarter and three quarters of its lane.
#[cfg(target_os = "android")]
fn position(scene: &xen::Scene<usize>) -> f32 {
    use xen::Primitive::Quad;
    for pair in scene.primitives.windows(2) {
        if let [
            Quad {
                rect: lane,
                color: 0x25384a,
                ..
            },
            Quad {
                rect: thumb,
                color: 0x72e7be,
                ..
            },
        ] = pair
        {
            return (2. * (thumb.x - lane.x) + thumb.w) / lane.w - 0.5;
        }
    }
    panic!("MotionLab: missing Squeeze thumb");
}

#[cfg(target_os = "android")]
struct Lab {
    app: xen::AndroidApp,
    tracks: tracks::Tracks,
    viewport: (i32, i32),
    bounds: xen::Rect,
    trial: u32,
    reversal: Reversal,
    painted: Option<(f32, bool)>,
}
#[cfg(target_os = "android")]
impl xen::Render for Lab {
    type Action = usize;
    fn renderer_changed(&mut self, status: xen::RendererStatus) {
        eprintln!("MotionLab software_adapter={}", status.software_adapter);
        eprintln!("MotionLab backend={:?}", status.active);
    }
    fn event(&mut self, action: usize, event: xen::Event) -> bool {
        if action == 0 && event == xen::Event::Press {
            let now = std::time::Instant::now();
            if let Reversal::Outbound { start, .. } = self.reversal {
                // Sample the outgoing transition at this press, not at the last
                // display refresh. The unchanged target cannot start a segment.
                let mut sample = xen::Scene::default();
                sample.reset(self.bounds);
                self.tracks.render(&mut sample, self.bounds);
                eprintln!(
                    "MotionLab reversal_from={} input_ms={} trial={}",
                    position(&sample),
                    now.duration_since(start).as_millis(),
                    self.trial
                );
                self.reversal = Reversal::Returning { frames: 0 };
            } else {
                if self.trial == 0
                    && let Some(window) = self.app.native_window()
                {
                    eprintln!("MotionLab format={:?}", window.format());
                }
                self.trial += 1;
                self.reversal = Reversal::Outbound {
                    start: now,
                    signaled: false,
                };
            }
        }
        self.tracks.event(action, event)
    }
    fn frame_finished(&mut self) {
        let trial = self.trial;
        match &mut self.reversal {
            Reversal::Outbound { start, signaled }
                if !*signaled && start.elapsed().as_millis() >= 150 =>
            {
                *signaled = true;
                eprintln!("MotionLab reversal_window trial={trial}");
            }
            Reversal::Returning { frames } => {
                let Some((value, settled)) = self.painted.take() else {
                    return;
                };
                *frames += 1;
                if *frames == 1 {
                    eprintln!("MotionLab reversal_frame={value} trial={trial}");
                } else if *frames == 4 || (settled && *frames < 4) {
                    eprintln!("MotionLab reversal_later={value} trial={trial}");
                }
                if settled {
                    self.reversal = Reversal::Idle;
                    eprintln!("MotionLab reversal_settled trial={trial}");
                }
            }
            _ => {}
        }
    }
    fn render(
        &mut self,
        scene: &mut xen::Scene<usize>,
        bounds: xen::Rect,
    ) -> Option<std::time::Duration> {
        // Capture the same layout the shared sample paints. The input driver
        // and screencap use physical display coordinates, including insets.
        let content = self.app.content_rect();
        let size = (content.right - content.left, content.bottom - content.top);
        if size.0 > 0 && size.1 > 0 && (size != self.viewport || bounds != self.bounds) {
            self.viewport = size;
            let layout = tracks::Layout::new(bounds);
            let px = |y: f32| (y * size.1 as f32 / bounds.h).round() as i32;
            let [top, bottom] = layout.lanes.map(|lane| px(lane.y + lane.h / 2.));
            eprintln!(
                "MotionLab viewport={}x{} origin={},{} tracks={},{} list={},{}",
                size.0,
                size.1,
                content.left,
                content.top,
                top,
                bottom,
                px(layout.list.y),
                px(layout.list.y + layout.list.h),
            );
        }
        self.bounds = bounds;
        let delay = self.tracks.render(scene, bounds);
        if matches!(self.reversal, Reversal::Returning { .. }) {
            self.painted = Some((position(scene), delay.is_none()));
        }
        delay
    }
}
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: xen::AndroidApp) {
    use xen::{Backend, run};
    let backend = if cfg!(feature = "gl") {
        Backend::OpenGl
    } else if cfg!(feature = "vulkan") {
        Backend::Vulkan
    } else {
        Backend::Software
    };
    let lab = Lab {
        app: app.clone(),
        tracks: tracks::Tracks::default(),
        viewport: (0, 0),
        bounds: xen::Rect::default(),
        trial: 0,
        reversal: Reversal::Idle,
        painted: None,
    };
    match run("Motion lab", backend, lab, app) {
        Ok(()) => eprintln!("MotionLab returned"),
        Err(error) => eprintln!("motion lab surface: {error}"),
    }
}
