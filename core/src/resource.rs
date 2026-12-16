use crate::{Element, Primitive, Rect, Scene};
use std::sync::Arc;
fn fresh() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(2);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
/// Immutable, cheap-to-clone backing store. Resource identifiers are local to the process.
#[derive(Clone)]
pub struct Resource {
    id: usize,
    data: Arc<[u8]>,
}
impl Resource {
    /// Give these bytes a fresh identity, even if another resource has identical contents.
    pub fn new(data: impl Into<Arc<[u8]>>) -> Self {
        Self {
            id: fresh(),
            data: data.into(),
        }
    }
    /// Process-local cache key shared by clones. Do not persist it across runs.
    pub fn id(&self) -> usize {
        self.id
    }
    /// Borrow the original bytes without copying them.
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
}
/// A shared raster image. Painting scales the full picture to the element bounds
/// and clips the result, without stretching the visible portion separately.
#[derive(Clone)]
pub struct Picture {
    data: Resource,
    width: u32,
    height: u32,
}
impl Picture {
    /// Packed straight-alpha RGBA, top row first.
    /// Return `None` for zero dimensions, overflow of the byte count in `u32`,
    /// or any length other than four bytes per pixel.
    pub fn rgba(width: u32, height: u32, data: impl Into<Arc<[u8]>>) -> Option<Self> {
        let data = Resource::new(data);
        let len = width.checked_mul(height)?.checked_mul(4)?;
        (len > 0 && len as usize == data.bytes().len()).then_some(Self {
            data,
            width,
            height,
        })
    }
    /// Source width and height in pixels, independent of the painted size.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    /// Borrow the shared RGBA data and its cache identity.
    pub fn resource(&self) -> &Resource {
        &self.data
    }
}
impl<A: Copy> Element<A> for &Picture {
    fn paint(self, s: &mut Scene<A>, rect: Rect) {
        let clip = s.visible(rect);
        if clip.w > 0. && clip.h > 0. {
            s.primitives.push(Primitive::Image {
                rect,
                clip,
                image: self.clone(),
            });
        }
    }
}
/// A picture whose pixels are replaced while it is shown: the finished frame of another
/// process, a video, a remote screen. It keeps one identity across frames, so each renderer
/// keeps one texture for it and the shared atlas never grows with it. Painting scales the
/// full surface to the element bounds and clips the result.
#[derive(Clone)]
pub struct Surface {
    id: usize,
    version: usize,
    width: u32,
    height: u32,
    pixels: Arc<dyn AsRef<[u8]> + Send + Sync>,
}
impl Surface {
    /// Packed premultiplied-alpha RGBA, top row first. The owner of the pixels is kept
    /// and read in place for as long as a frame shows them; the scene never copies them.
    /// Return `None` for zero dimensions, overflow of the byte count in `u32`,
    /// or fewer than four bytes per pixel.
    pub fn new(
        width: u32,
        height: u32,
        pixels: impl AsRef<[u8]> + Send + Sync + 'static,
    ) -> Option<Self> {
        let mut surface = Self {
            id: fresh(),
            version: 0,
            width: 0,
            height: 0,
            pixels: Arc::new([0u8; 0]),
        };
        surface.replace(width, height, pixels).then_some(surface)
    }
    /// Show other pixels, of any size, under the same identity.
    /// Refused pixels (see [`Surface::new`]) return `false` and leave the surface as it was.
    pub fn replace(
        &mut self,
        width: u32,
        height: u32,
        pixels: impl AsRef<[u8]> + Send + Sync + 'static,
    ) -> bool {
        let fits = width
            .checked_mul(height)
            .and_then(|area| area.checked_mul(4))
            .is_some_and(|len| len > 0 && pixels.as_ref().len() >= len as usize);
        if fits {
            (self.width, self.height) = (width, height);
            self.version = fresh();
            self.pixels = Arc::new(pixels);
        }
        fits
    }
    /// Source width and height in pixels, independent of the painted size.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    /// Process-local identity kept across [`Surface::replace`] and shared by clones.
    pub fn id(&self) -> usize {
        self.id
    }
    /// Process-local identity of the pixels now shown; every replacement has another.
    pub fn version(&self) -> usize {
        self.version
    }
    /// The pixels now shown, or nothing if their owner no longer lends the declared size.
    pub fn bytes(&self) -> &[u8] {
        let len = self.width as usize * self.height as usize * 4;
        (*self.pixels).as_ref().get(..len).unwrap_or_default()
    }
}
impl<A: Copy> Element<A> for &Surface {
    fn paint(self, s: &mut Scene<A>, rect: Rect) {
        let clip = s.visible(rect);
        if clip.w > 0. && clip.h > 0. {
            s.primitives.push(Primitive::Surface {
                rect,
                clip,
                surface: self.clone(),
            });
        }
    }
}
