//! What stands in the place of the graphics renderers in a build that has none of them (D-0067).
//!
//! Nobody can have one of these, so what the hosts do with them is never reached and nothing is built for it. A renderer
//! that is asked for fails as one does that the build has not.
use crate::{Backend, Presentation, Raster, RendererFailure, host::Win, timing};
use raw_window_handle::HasDisplayHandle;
use std::{convert::Infallible, fmt::Debug};

pub(crate) type Attempt<T> = Result<T, (RendererFailure, String)>;

pub(crate) enum Driver {}
pub(crate) enum Target {}
pub(crate) enum Gpu {}
pub(crate) enum Painter {}
pub(crate) enum Choice {}

pub(crate) struct Device {
    pub(crate) software_adapter: bool,
    pub(crate) rows: u32,
    pub(crate) proven: bool,
    none: Infallible,
}

impl Driver {
    pub(crate) fn open(
        _: impl HasDisplayHandle + Debug + Send + Sync + 'static,
        backend: Backend,
    ) -> Attempt<Self> {
        Err(crate::renderer::not_built(backend))
    }

    pub(crate) fn choose(self, _: &Win, _: bool, _: Presentation) -> Attempt<(Choice, Target)> {
        match self {}
    }
}

impl Choice {
    pub(crate) fn open(self, _: bool) -> Attempt<Device> {
        match self {}
    }

    #[cfg(not(target_os = "android"))]
    pub(crate) fn rehearse(self, _: bool, _: &Raster, _: (u32, u32)) -> Attempt<(Device, Painter)> {
        match self {}
    }
}

impl Device {
    pub(crate) fn backend(&self) -> Backend {
        match self.none {}
    }

    pub(crate) fn surface(&self, _: &Win, _: bool, _: Presentation) -> Attempt<Target> {
        match self.none {}
    }
}

impl Gpu {
    pub(crate) fn new(_: &mut Device, _: Win, target: Target, _: Option<Painter>) -> Attempt<Self> {
        match target {}
    }

    #[cfg(not(target_os = "android"))]
    pub(crate) fn waits(&self) -> bool {
        match *self {}
    }

    #[cfg(not(target_os = "android"))]
    pub(crate) fn cuts(&self) -> bool {
        match *self {}
    }

    pub(crate) fn draw(
        &mut self,
        _: &mut Device,
        _: &Raster,
        _: u32,
        _: u32,
        _: timing::Frame,
    ) -> Result<bool, String> {
        match *self {}
    }
}
