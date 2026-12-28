use crate::Backend;

/// The default prefers a hardware adapter. A manual selection never tries a
/// higher-ranked API, while Exact preserves the strict single-backend runner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Renderer {
    /// Try the system's own GPU interface first (Metal on Apple systems), then Vulkan and OpenGL, rejecting
    /// detected software adapters, before falling back to CPU rendering.
    #[default]
    Auto,
    /// Start with the specified backend, allowing software adapters and fallback
    /// to later choices in the Metal → Vulkan → OpenGL → software order.
    Prefer(Backend),
    /// Require this backend without fallback, even if presentation fails.
    Exact(Backend),
}
/// How the frames of a GPU renderer reach the screen. The software renderer hands each frame to the system as it is
/// and is not affected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presentation {
    /// A finished frame replaces one that is still waiting, so the newest picture is shown at the next refresh:
    /// the least delay between input and picture. Where the system does not offer it, [`Presentation::Queued`] is used.
    /// The system keeps more surface buffers for it (measured on one phone: five instead of four full-window buffers).
    #[default]
    Latest,
    /// Every frame waits its turn at the display's rhythm: the fewest surface buffers, and about one refresh more
    /// between a frame and the screen (measured on the same phone: about 44 ms instead of 28 ms at 60 Hz).
    Queued,
}
/// Why a renderer attempt failed before the host tried another backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererFailure {
    /// This build does not include the requested GPU backend.
    NotCompiled,
    /// Window surface creation or selection of a compatible surface format failed.
    Surface,
    /// No suitable adapter could be acquired for this surface.
    Adapter,
    /// Automatic selection rejected an adapter identified as software.
    SoftwareAdapter,
    /// The selected adapter could not provide a device.
    Device,
    /// Validation of the graphics pipeline failed.
    Pipeline,
    /// Drawing or presenting a frame failed on the active GPU backend.
    Presentation,
}

/// The actual surface and any unsuccessful attempts, in order. Never includes
/// adapter names, machine identifiers or raw driver diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RendererStatus {
    /// Backend selected for the current surface, possibly after fallback.
    pub active: Backend,
    /// True if the active GPU backend identified its adapter as software.
    /// The dedicated CPU backend does not use an adapter.
    pub software_adapter: bool,
    /// Unsuccessful backends and their reasons in attempt order for this renderer selection.
    pub failures: Vec<(Backend, RendererFailure)>,
}

/// Why a renderer cannot be had that was left out of this build.
pub(crate) fn not_built(backend: Backend) -> (RendererFailure, String) {
    let error = match backend {
        Backend::Metal if !cfg!(target_vendor = "apple") => "Metal exists only on Apple systems",
        Backend::Metal => "this build has no Metal: the feature `metal` of xen-ui is off",
        Backend::Vulkan => "this build has no Vulkan: the feature `vulkan` of xen-ui is off",
        Backend::OpenGl if cfg!(target_vendor = "apple") => "there is no OpenGL on Apple systems",
        Backend::OpenGl => "this build has no OpenGL: the feature `gl` of xen-ui is off",
        Backend::Software => unreachable!("software is always there"),
    };
    (RendererFailure::NotCompiled, error.into())
}

pub(crate) struct Plan {
    pub preference: Renderer,
    pub status: RendererStatus,
}
impl Plan {
    pub fn new(preference: Renderer) -> Self {
        let active = match preference {
            // Metal exists only on Apple systems; elsewhere an attempt would be a failure known in advance.
            Renderer::Auto if cfg!(target_vendor = "apple") => Backend::Metal,
            Renderer::Auto => Backend::Vulkan,
            Renderer::Prefer(b) | Renderer::Exact(b) => b,
        };
        Self {
            preference,
            status: RendererStatus {
                active,
                software_adapter: false,
                failures: Vec::new(),
            },
        }
    }
    /// An unsuccessful attempt, whether made by the loop or by the thread opening the driver.
    pub fn failed(&mut self, (reason, error): (RendererFailure, String)) -> Result<(), String> {
        log::warn!(
            "{:?} renderer unavailable ({reason:?}): {error}",
            self.status.active
        );
        if self.advance(reason) {
            Ok(())
        } else {
            Err(error)
        }
    }

    pub fn advance(&mut self, reason: RendererFailure) -> bool {
        if matches!(self.preference, Renderer::Exact(_)) {
            return false;
        }
        let active = self.status.active;
        self.status.active = match active {
            Backend::Metal => Backend::Vulkan,
            Backend::Vulkan => Backend::OpenGl,
            Backend::OpenGl => Backend::Software,
            Backend::Software => return false,
        };
        self.status.failures.push((active, reason));
        self.status.software_adapter = false;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Backend::*;
    #[test]
    fn runtime_failure_continues_after_startup_failure() {
        let mut plan = Plan::new(Renderer::Prefer(Vulkan));
        plan.preference = Renderer::Auto;
        assert_eq!(plan.status.active, Vulkan);
        assert!(plan.advance(RendererFailure::SoftwareAdapter));
        assert_eq!(plan.status.active, OpenGl);
        assert!(plan.advance(RendererFailure::Presentation));
        assert_eq!(plan.status.active, Software);
        assert!(!plan.advance(RendererFailure::Surface));
        assert_eq!(
            plan.status.failures,
            [
                (Vulkan, RendererFailure::SoftwareAdapter),
                (OpenGl, RendererFailure::Presentation)
            ]
        );
    }
    #[test]
    fn manual_and_strict_selection_never_promote_the_backend() {
        let mut plan = Plan::new(Renderer::Prefer(OpenGl));
        assert_eq!(plan.status.active, OpenGl);
        assert!(plan.advance(RendererFailure::Device));
        assert_eq!(plan.status.active, Software);
        assert!(!Plan::new(Renderer::Exact(Vulkan)).advance(RendererFailure::Adapter));
        assert!(!Plan::new(Renderer::Prefer(Software)).advance(RendererFailure::Device));
    }
    #[test]
    fn automatic_selection_starts_with_the_interface_the_system_has() {
        let first = Plan::new(Renderer::Auto).status.active;
        assert_eq!(first == Metal, cfg!(target_vendor = "apple"));
        assert_eq!(first == Vulkan, !cfg!(target_vendor = "apple"));
    }
    #[test]
    fn metal_falls_back_through_every_later_choice() {
        let mut plan = Plan::new(Renderer::Prefer(Metal));
        assert!(plan.advance(RendererFailure::NotCompiled));
        assert_eq!(plan.status.active, Vulkan);
        assert!(plan.advance(RendererFailure::Adapter));
        assert_eq!(plan.status.active, OpenGl);
        assert!(plan.advance(RendererFailure::NotCompiled));
        assert_eq!(plan.status.active, Software);
        assert_eq!(plan.status.failures.len(), 3);
        assert!(!Plan::new(Renderer::Exact(Metal)).advance(RendererFailure::NotCompiled));
    }
}
