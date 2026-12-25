//! Glyphs drawn elsewhere, set down pixel for pixel in any ink (D-0054).
use crate::{Primitive, Resource, Scene};
use std::sync::Arc;

/// The pixels of one glyph: how much of each its ink covers, or colours of its own. Clones share them, and the
/// identity the engine keeps them ready to draw under.
#[derive(Clone)]
pub struct Mask(Arc<Pixels>);

struct Pixels {
    data: Resource,
    size: (u32, u32),
    coloured: bool,
}

impl Mask {
    /// The most pixels a side may have: as many as the largest glyph the engine draws from a typeface.
    pub const MAX_SIDE: u32 = 4096;

    /// One byte for each pixel, row by row from the top and nothing between. Zero leaves what is there, 255 is all
    /// ink.
    ///
    /// `None` if a side has no pixel or more than [`MAX_SIDE`](Self::MAX_SIDE), or for any other number of bytes.
    pub fn coverage(width: u32, height: u32, data: impl Into<Arc<[u8]>>) -> Option<Self> {
        Self::new((width, height), false, data.into())
    }

    /// Red, green, blue and alpha of each pixel, not multiplied, for a glyph that has colours of its own. The ink of
    /// a run does not change them.
    ///
    /// `None` as for [`coverage`](Self::coverage), with four bytes a pixel.
    pub fn rgba(width: u32, height: u32, data: impl Into<Arc<[u8]>>) -> Option<Self> {
        Self::new((width, height), true, data.into())
    }

    fn new(size: (u32, u32), coloured: bool, data: Arc<[u8]>) -> Option<Self> {
        let sides = 1..=Self::MAX_SIDE;
        if !sides.contains(&size.0) || !sides.contains(&size.1) {
            return None;
        }
        let bytes = size.0 * size.1 * if coloured { 4 } else { 1 };
        (data.len() == bytes as usize).then(|| {
            Self(Arc::new(Pixels {
                data: Resource::new(data),
                size,
                coloured,
            }))
        })
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.0.size
    }

    /// Whether it has colours of its own.
    pub fn coloured(&self) -> bool {
        self.0.coloured
    }

    /// Its bytes, and the identity they are kept under.
    pub fn resource(&self) -> &Resource {
        &self.0.data
    }
}

/// A run of glyphs that are given as [masks](Mask), each at its place: a text whose face is not here, a font that is
/// made of pixels, glyphs another program drew.
///
/// It is drawn in any ink, one pixel of a mask on one pixel of the window. It is never scaled and never blurred,
/// whatever the zoom of the application and the group it is in, so make it for the size it is shown at: a unit covers
/// [`system_scale`](Scene::system_scale) times [`ui_scale`](Scene::ui_scale) pixels.
///
/// Keep it across frames. Clones share the run and its identity, and one that stays where it was costs a frame what a
/// text that stays does.
///
/// ```
/// use xen_scene::{Glyphs, Mask, Rect, Scene};
///
/// // A bar of a pixel font, twice, with a pixel between the two.
/// let bar = Mask::coverage(1, 3, [255, 255, 128]).unwrap();
/// let bars = Glyphs::new([(bar.clone(), (0, 0)), (bar, (2, 0))]);
///
/// let mut scene = Scene::<()>::default();
/// scene.reset(Rect::new(0., 0., 320., 200.));
/// scene.glyphs(8., 8., &bars, 0xffffff);
/// scene.glyphs(8., 16., &bars, 0xff8000);
/// ```
#[derive(Clone)]
pub struct Glyphs {
    id: usize,
    masks: Arc<[(Mask, (i32, i32))]>,
}

impl Glyphs {
    /// A run of these masks, painted in their order. The place of each is where its top left pixel is, counted in
    /// pixels to the right and down from where the run is painted.
    pub fn new(masks: impl IntoIterator<Item = (Mask, (i32, i32))>) -> Self {
        Self {
            id: crate::resource::fresh(),
            masks: masks.into_iter().collect(),
        }
    }

    /// The identity of the run. Clones share it.
    pub fn id(&self) -> usize {
        self.id
    }

    /// The masks and their places, in the order they are painted.
    pub fn masks(&self) -> &[(Mask, (i32, i32))] {
        &self.masks
    }
}

impl<A: Copy> Scene<A> {
    /// Paints a run of glyphs in opaque `0xRRGGBB`, from the point `(x, y)`. A point between two pixels, as in a group
    /// that moves, is taken to the nearest of them, like the letters of a text.
    pub fn glyphs(&mut self, x: f32, y: f32, glyphs: &Glyphs, color: u32) {
        if !glyphs.masks.is_empty() {
            self.primitives.push(Primitive::Glyphs {
                x,
                y,
                glyphs: glyphs.clone(),
                color,
                clip: self.clip,
            });
        }
    }
}
