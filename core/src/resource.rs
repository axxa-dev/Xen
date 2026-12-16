use crate::{Element, Primitive, Rect, Scene};
use std::sync::Arc;
/// Immutable, cheap-to-clone backing store. Resource identifiers are local to the process.
#[derive(Clone)]
pub struct Resource {
    id: usize,
    data: Arc<[u8]>,
}
impl Resource {
    /// Give these bytes a fresh identity, even if another resource has identical contents.
    pub fn new(data: impl Into<Arc<[u8]>>) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(2);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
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
