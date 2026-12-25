#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]
mod canvas;
mod emoji;
mod label;
mod picture;
mod slant;
mod typeface;
pub use canvas::{Affine, Canvas, Frame, Image, Stencil, coverage};
pub use label::{Align, Label, TextSize};
pub use typeface::Typeface;

/// What a renderer of a scene's text needs: the face instances, the shaped glyphs and the fallback lookup that
/// measuring already used, so that what is drawn is what was measured. Applications use [`Typeface`] and [`Label`].
pub mod render {
    pub use crate::emoji::is_picture;
    pub use crate::label::Simple;
    #[cfg(not(feature = "bundled-font"))]
    pub use crate::label::missing_font;
    pub use crate::picture::Picture;
    pub use crate::slant::Slant;
    pub use crate::typeface::{Design, Drawn, Face, Fallbacks, Mask, Metrics, mask_fits, shape};
}
