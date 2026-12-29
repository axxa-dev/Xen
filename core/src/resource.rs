use crate::{Element, Primitive, Rect, Scene};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};
pub(super) fn fresh() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(2);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
/// Immutable, cheap-to-clone backing store. Resource identifiers are local to the process.
#[derive(Clone)]
pub struct Resource {
    id: usize,
    index: u32,
    data: Bytes,
}
#[derive(Clone)]
enum Bytes {
    Shared(Arc<[u8]>),
    Embedded(&'static [u8]),
}
impl Resource {
    /// Give these bytes a fresh identity, even if another resource has identical contents.
    pub fn new(data: impl Into<Arc<[u8]>>) -> Self {
        Self::indexed(data, 0)
    }
    /// Give a member of a collection its own cache identity while sharing the byte store.
    pub fn indexed(data: impl Into<Arc<[u8]>>, index: u32) -> Self {
        Self {
            id: fresh(),
            index,
            data: Bytes::Shared(data.into()),
        }
    }
    /// Borrow bytes that live as long as the program, such as `include_bytes!` data, instead of copying them
    /// into shared storage. The identity is fresh, as for [`Self::new`].
    pub fn embedded(data: &'static [u8]) -> Self {
        Self {
            id: fresh(),
            index: 0,
            data: Bytes::Embedded(data),
        }
    }
    /// Zero-based member of a collection, zero for an individual resource.
    pub fn index(&self) -> u32 {
        self.index
    }
    /// Process-local cache key shared by clones. Do not persist it across runs.
    pub fn id(&self) -> usize {
        self.id
    }
    /// Borrow the original bytes without copying them.
    pub fn bytes(&self) -> &[u8] {
        match &self.data {
            Bytes::Shared(data) => data,
            Bytes::Embedded(data) => data,
        }
    }
}

/// Application-owned last resort for an uncovered Unicode scalar. A provider and
/// its clones denote one stable mapping. Replace it to change the answers.
/// No provider is installed by default, including in a window-free host.
#[derive(Clone)]
pub struct FontProvider(Arc<Provider>, Option<Arc<Deferred>>);

// Transient decisions belong to a scene, not the shared FIFO. A pending
// measurement must still be pending at paint time, even with zero retention.
#[derive(Default)]
pub(super) struct Deferred {
    any: AtomicBool,
    chars: Mutex<HashSet<char>>,
}
impl Deferred {
    pub(super) fn reset(&self) {
        if self.any.swap(false, Ordering::Relaxed) {
            self.chars.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }
}

impl<A> Scene<A> {
    /// True if this frame encountered unfinished font lookup. Check again
    /// after raster preparation, which can be the first consumer of a label.
    pub fn fonts_pending(&self) -> bool {
        self.font_deferred
            .as_ref()
            .is_some_and(|frame| frame.any.load(Ordering::Relaxed))
    }
}

struct Provider {
    id: usize,
    lookup: Box<dyn Fn(char) -> Poll<Option<Resource>> + Send + Sync>,
    capacity: usize,
    cache: Mutex<Decisions>,
}

#[derive(Default)]
struct Decisions {
    answers: HashMap<char, Arc<OnceLock<Poll<Option<Resource>>>>>,
    order: VecDeque<char>,
}

impl FontProvider {
    /// Keep up to 4096 answers, including misses. Return a face (for example a
    /// `Typeface`) with an outline for the character, or `None`. The function runs
    /// synchronously. A bounded walk can instead return a Poll of the same
    /// answer: Pending defers this scalar until the next frame.
    pub fn new<T: Into<Resource>, R: Into<Poll<Option<T>>>>(
        lookup: impl Fn(char) -> R + Send + Sync + 'static,
    ) -> Self {
        Self::with_capacity(4096, lookup)
    }

    /// As [Self::new], with a FIFO limit in distinct scalars. Zero disables
    /// retention. An evicted answer must be reproducible, at any text size.
    pub fn with_capacity<T: Into<Resource>, R: Into<Poll<Option<T>>>>(
        capacity: usize,
        lookup: impl Fn(char) -> R + Send + Sync + 'static,
    ) -> Self {
        Self(
            Arc::new(Provider {
                id: fresh(),
                lookup: Box::new(move |ch| lookup(ch).into().map(|face| face.map(Into::into))),
                capacity,
                cache: Mutex::default(),
            }),
            None,
        )
    }

    /// Register before layout on each frame. Reset removes the registration,
    /// not the cached decisions. Explicit fallback faces always come first.
    pub fn install<A>(&self, scene: &mut Scene<A>) {
        let frame = scene.font_deferred.get_or_insert_with(Arc::default);
        scene.font_provider = Some(Self(self.0.clone(), Some(frame.clone())));
    }

    /// Identity of this mapping, for prepared text runs.
    pub fn id(&self) -> usize {
        self.0.id
    }

    /// Return an immediately available resource. Use [Self::poll] to
    /// distinguish an unfinished search from a permanent miss.
    pub fn resolve(&self, ch: char) -> Option<Resource> {
        match self.poll(ch) {
            Poll::Ready(face) => face,
            Poll::Pending => None,
        }
    }

    /// Consult the shared decisions or advance one search. On a handle
    /// installed with [Self::install], Pending is stable until scene reset.
    /// On a standalone handle, each call can make progress.
    pub fn poll(&self, ch: char) -> Poll<Option<Resource>> {
        if let Some(frame) = &self.1
            && frame.any.load(Ordering::Relaxed)
            && frame
                .chars
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&ch)
        {
            return Poll::Pending;
        }
        let answer = self.lookup(ch);
        if answer.is_pending()
            && let Some(frame) = &self.1
        {
            frame
                .chars
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(ch);
            frame.any.store(true, Ordering::Relaxed);
        }
        answer
    }

    fn lookup(&self, ch: char) -> Poll<Option<Resource>> {
        let provider = &self.0;
        if provider.capacity == 0 {
            return (provider.lookup)(ch);
        }
        // Share one in-flight answer across threads. No lock on the table is
        // held while the application resolves this (or another) scalar.
        let mut decisions = provider.cache.lock().unwrap_or_else(|e| e.into_inner());
        let slot = if let Some(existing) = decisions.answers.get_mut(&ch) {
            if existing.get().is_some_and(Poll::is_pending) {
                *existing = Arc::default();
            }
            existing.clone()
        } else {
            if decisions.order.len() == provider.capacity
                && let Some(oldest) = decisions.order.pop_front()
            {
                decisions.answers.remove(&oldest);
            }
            let slot = Arc::new(OnceLock::new());
            decisions.order.push_back(ch);
            decisions.answers.insert(ch, slot.clone());
            slot
        };
        drop(decisions);
        slot.get_or_init(|| (provider.lookup)(ch)).clone()
    }
}
/// How a [Picture] or [Surface] selects source pixels at a different size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sampling {
    /// Average covered source pixels on each shrinking axis. Other axes use nearest.
    #[default]
    Area,
    /// Always take the pixel under the destination pixel's centre, even when
    /// shrinking. Use for code grids, pixel art and other discrete content.
    Nearest,
}

/// A shared raster image. Painting scales the full picture to the element bounds
/// and clips the result, without stretching the visible portion separately.
#[derive(Clone)]
pub struct Picture {
    data: Resource,
    width: u32,
    height: u32,
    /// Sampling for this drawing, independent of other clones of the same pixels.
    pub sampling: Sampling,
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
            sampling: Sampling::default(),
        })
    }
    /// Choose how to scale this picture without copying its pixels.
    #[must_use]
    pub fn sampling(mut self, sampling: Sampling) -> Self {
        self.sampling = sampling;
        self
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
/// process, a video, a remote screen. Its identity survives replacement, and its
/// pixels never enter the shared atlas. Painting scales the full surface to the
/// element bounds before clipping; [Sampling::Area] can cache a reduced copy.
#[derive(Clone)]
pub struct Surface {
    id: usize,
    version: usize,
    width: u32,
    height: u32,
    pixels: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Sampling for this drawing, preserved by [Self::replace].
    pub sampling: Sampling,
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
            sampling: Sampling::default(),
        };
        surface.replace(width, height, pixels).then_some(surface)
    }
    /// Choose how to scale this surface without copying its pixels.
    #[must_use]
    pub fn sampling(mut self, sampling: Sampling) -> Self {
        self.sampling = sampling;
        self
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
