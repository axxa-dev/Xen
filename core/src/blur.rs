use crate::{Primitive, Rect, Scene};

/// The physical sampling grid of a logical Gaussian backdrop filter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blur {
    /// Standard deviation in logical scene units.
    pub sigma: f32,
    /// Physical pixels per grid cell on both axes: 1, 2 or 4.
    pub downsample: u32,
}
impl Blur {
    /// Full-resolution sampling, with kernel support of five standard deviations.
    pub const fn new(sigma: f32) -> Self {
        Self {
            sigma,
            downsample: 1,
        }
    }
    /// Choose full (1), half (2) or quarter (4) resolution per axis.
    /// Reduced grids box-filter first and interpolate back to the original size.
    pub const fn downsample(mut self, step: u32) -> Self {
        self.downsample = step;
        self
    }
}
impl From<f32> for Blur {
    fn from(sigma: f32) -> Self {
        Self::new(sigma)
    }
}
impl<A: Copy> Scene<A> {
    /// Replace the already painted backdrop under these bounds with a Gaussian
    /// blur. A scalar selects full resolution. Open layers contribute at full
    /// strength until composed. Clips limit the result, not its source halo.
    /// Nonpositive or nonfinite sigma, unsupported grids and kernels wider
    /// than 65535 grid cells on either side are omitted. Adds no target.
    pub fn backdrop_blur(&mut self, bounds: Rect, blur: impl Into<Blur>) {
        let blur = blur.into();
        if !blur.sigma.is_finite() || blur.sigma <= 0. || !matches!(blur.downsample, 1 | 2 | 4) {
            return;
        }
        let bounds = self.visible(bounds);
        if bounds.w > 0.
            && bounds.h > 0.
            && [bounds.x, bounds.y, bounds.w, bounds.h]
                .into_iter()
                .all(f32::is_finite)
        {
            self.primitives
                .push(Primitive::BackdropBlur { bounds, blur });
        }
    }
}
