//! Android must receive damage at lock time, not after rasterization.
use crate::damage::Damage;

// A platform may expand the request to cover an older buffer. Always include
// our own delta, and never write past the actual width into row padding.
fn transfer_area(mut requested: Damage, actual: [i32; 4], width: u32, height: u32) -> Damage {
    let [l, t, r, b] = actual;
    if l < r && t < b {
        let [x, y, right, bottom] = requested.0;
        requested = Damage([
            x.min(l.max(0) as u32),
            y.min(t.max(0) as u32),
            right.max(r.max(0) as u32),
            bottom.max(b.max(0) as u32),
        ]);
    }
    requested.clipped(width, height)
}

// T is MaybeUninit<u8> on the native surface; the tests use initialized bytes.
fn blit<T>(
    source: &[u32],
    width: usize,
    destination: &mut [T],
    stride: usize,
    area: Damage,
    byte: impl Fn(u8) -> T,
) {
    let [l, t, r, b] = area.0.map(|v| v as usize);
    for y in t..b {
        let row = &mut destination[(y * stride + l) * 4..(y * stride + r) * 4];
        for (dst, &color) in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&source[y * width + l..y * width + r])
        {
            let [_, red, green, blue] = color.to_be_bytes();
            *dst = [byte(red), byte(green), byte(blue), byte(255)];
        }
    }
}

#[cfg(target_os = "android")]
mod surface {
    use super::*;
    use crate::{Raster, damage::History, timing::Frame};
    use winit::platform::android::activity::ndk::{
        hardware_buffer_format::HardwareBufferFormat as Format,
        native_window::{NativeWindow, Rect},
    };

    #[derive(Default)]
    pub(crate) struct AndroidCpu {
        geometry: (u32, u32),
        pixels: Vec<u32>,
        history: History,
    }
    impl AndroidCpu {
        pub fn draw(
            &mut self,
            native: &NativeWindow,
            raster: &Raster,
            width: u32,
            height: u32,
            scale: f32,
            mut clock: Frame,
        ) -> Result<(), String> {
            if self.geometry != (width, height) {
                native
                    .set_buffers_geometry(
                        width.try_into().map_err(|_| "Invalid width")?,
                        height.try_into().map_err(|_| "Invalid height")?,
                        Some(Format::R8G8B8X8_UNORM),
                    )
                    .map_err(|e| e.to_string())?;
                self.pixels.resize(width as usize * height as usize, 0);
                self.geometry = (width, height);
            }
            // The retained image is ours and is exactly one frame old. The
            // compositor's buffer age is accounted for by lock's output region.
            let update = self.history.advance(raster.damage, 1, width, height, scale);
            let update = raster.replay_regions(update, width, height);
            // ANativeWindow accepts one dirty rectangle, even when the
            // retained CPU image only needs two small, separate updates.
            let mut request = update.bounds();
            if request.0 == [0; 4] {
                request = Damage([0, 0, width, height]);
            }
            let [left, top, right, bottom] = request.0.map(|v| v as i32);
            let mut dirty = Rect {
                left,
                top,
                right,
                bottom,
            };
            let mut target = native.lock(Some(&mut dirty)).map_err(|e| e.to_string())?;
            if (target.width(), target.height()) != (width as usize, height as usize)
                || target.stride() < target.width()
                || !matches!(
                    target.format(),
                    Format::R8G8B8X8_UNORM | Format::R8G8B8A8_UNORM
                )
            {
                return Err("Unexpected Android surface geometry or format".into());
            }
            let area = transfer_area(
                request,
                [dirty.left, dirty.top, dirty.right, dirty.bottom],
                width,
                height,
            );
            clock.lap();
            raster.software_regions(&mut self.pixels, width, height, update);
            clock.lap();
            let stride = target.stride();
            blit(
                &self.pixels,
                width as usize,
                target.bytes().ok_or("Unmappable Android surface")?,
                stride,
                area,
                std::mem::MaybeUninit::new,
            );
            drop(target);
            clock.presented(false);
            Ok(())
        }
    }
}
#[cfg(target_os = "android")]
pub(crate) use surface::AndroidCpu;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_native_region_restores_all_channels_without_writing_padding() {
        let source = [0x123456, 0xccaabb, 0xff0000, 0x102030, 0x00ff00, 0x0000ff];
        let mut target = [0xacu8; 5 * 2 * 4];
        let requested = Damage([2, 1, 3, 2]);
        let expanded = transfer_area(requested, [1, 0, 7, 2], 3, 2);
        blit(&source, 3, &mut target, 5, expanded, std::convert::identity);
        assert_eq!(&target[..4], &[0xac; 4]);
        assert_eq!(&target[4..12], &[0xcc, 0xaa, 0xbb, 255, 255, 0, 0, 255]);
        assert_eq!(&target[12..24], &[0xac; 12]);
        assert_eq!(&target[24..32], &[0, 255, 0, 255, 0, 0, 255, 255]);
        assert_eq!(&target[32..], &[0xac; 8]);
        assert_eq!(
            transfer_area(requested, [-1, -1, 1, 1], 3, 2),
            Damage([0, 0, 3, 2])
        );
        assert_eq!(transfer_area(requested, [0; 4], 3, 2), requested);
    }

    #[test]
    fn expanded_lock_copies_the_retained_gap_between_two_edits() {
        use crate::{Raster, Rect, Scene, damage::History};

        let (width, height, stride) = (94, 58, 97);
        let bounds = Rect::new(0., 0., width as f32, height as f32);
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        let mut history = History::default();
        let mut retained = vec![0; width * height];
        let mut requested = Damage::default();
        for color in [0x33bbaa, 0xee7744] {
            scene.reset(bounds);
            scene.quad(bounds, 0., 0x182634);
            scene.label(25., 19., 14., true, 0xffeecc, "Static");
            scene.quad(Rect::new(8., 5., 12., 9.), 3., color);
            scene.quad(Rect::new(72., 40., 11., 9.), 4., color);
            raster.prepare(&scene, 1.);
            let regions = history.advance(raster.damage, 1, width as u32, height as u32, 1.);
            raster.software_regions(&mut retained, width as u32, height as u32, regions);
            requested = regions.bounds();
        }
        assert_eq!(requested, Damage([8, 5, 83, 49]));
        let expanded = transfer_area(requested, [-2, 0, 100, 58], width as u32, height as u32);
        let mut target = vec![0xac; stride * height * 4];
        blit(
            &retained,
            width,
            &mut target,
            stride,
            expanded,
            std::convert::identity,
        );
        let mut full = vec![0; width * height];
        raster.software(&mut full, width as u32, height as u32);
        for (row, reference) in target
            .chunks_exact(stride * 4)
            .zip(full.chunks_exact(width))
        {
            for (&rgba, color) in row.as_chunks::<4>().0.iter().zip(reference) {
                let [_, r, g, b] = color.to_be_bytes();
                assert_eq!(rgba, [r, g, b, 255]);
            }
            assert!(row[width * 4..].iter().all(|&b| b == 0xac));
        }
    }
}
