//! What is seen in a view.
//!
//! A picture is shown by the layer AppKit keeps for the view. Whatever else draws there puts a layer of its own above the
//! ones it finds, and none of them takes its layer away again. So that is done here, as soon as something else is seen.

use crate::view::View;
use objc2::{DefinedClass as _, rc::Retained};
use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_quartz_core::{CALayer, CATransaction};
use std::ptr::null;

/// A picture of `size` physical pixels, premultiplied `0xAARRGGBB`, which is seen through where it is `clear` and its
/// alpha says so.
pub(crate) fn picture(
    size: (u32, u32),
    pixels: &[u32],
    clear: bool,
) -> Option<CFRetained<CGImage>> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    if pixels.len() != width * height {
        return None;
    }
    // SAFETY: these are the bytes of the pixels, for as long as those are borrowed, and any byte is a `u8`.
    let bytes =
        unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), size_of_val(pixels)) };
    let data = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(bytes)));
    let alpha = if clear {
        CGImageAlphaInfo::PremultipliedFirst
    } else {
        CGImageAlphaInfo::NoneSkipFirst
    };
    let format = CGBitmapInfo(alpha.0 | CGImageByteOrderInfo::Order32Little.0);
    // SAFETY: the bytes are kept by the image, there are as many as its size asks for, and there is no table of decoding.
    unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            CGColorSpace::new_device_rgb().as_deref(),
            format,
            data.as_deref(),
            null(),
            true,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// What others put into the view, the oldest first.
fn above(layer: &CALayer) -> Vec<Retained<CALayer>> {
    // SAFETY: only the main thread changes the layers of a view, and only a view it runs asks.
    unsafe { layer.sublayers() }.map_or_else(Vec::new, |layers| layers.to_vec())
}

impl View {
    /// What draws there now is gone: its layers go with the first picture.
    pub(crate) fn take_pictures(&self) {
        self.setWantsLayer(true);
        let layers = self.layer().map_or(0, |layer| above(&layer).len());
        self.ivars().stale.set(layers);
    }

    /// Shows a picture of the whole view, as [`picture`] is given it.
    pub(crate) fn show_picture(&self, size: (u32, u32), pixels: &[u32], clear: bool) {
        let picture = picture(size, pixels, clear);
        self.show(picture.as_deref(), self.ivars().stale.take());
    }

    /// The layer that came last is seen in the whole view, and nothing under it.
    pub(crate) fn show_last(&self) {
        let layers = self.layer().map_or(0, |layer| above(&layer).len());
        self.show(None, layers.saturating_sub(1));
    }

    /// Shows `picture` and takes away as many layers, the oldest first: at once, and without an animation.
    fn show(&self, picture: Option<&CGImage>, stale: usize) {
        let Some(layer) = self.layer() else { return };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        // SAFETY: a picture is one of the things a layer shows.
        unsafe { layer.setContents(picture.map(AsRef::as_ref)) };
        for old in above(&layer).iter().take(stale) {
            old.removeFromSuperlayer();
        }
        CATransaction::commit();
    }
}
