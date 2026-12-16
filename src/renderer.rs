use crate::Backend;

/// The default prefers a hardware adapter. A manual selection never tries a
/// higher-ranked API, while Exact preserves the strict single-backend runner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Renderer {
    /// Try Vulkan and then OpenGL, rejecting detected software adapters,
    /// before falling back to CPU rendering.
    #[default]
    Auto,
    /// Start with the specified backend, allowing software adapters and fallback
    /// to later choices in the Vulkan → OpenGL → software order.
    Prefer(Backend),
    /// Require this backend without fallback, even if presentation fails.
    Exact(Backend),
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

pub(crate) struct Plan {
    pub preference: Renderer,
    pub status: RendererStatus,
}
impl Plan {
    pub fn new(preference: Renderer) -> Self {
        let active = match preference {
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
    pub fn advance(&mut self, reason: RendererFailure) -> bool {
        if matches!(self.preference, Renderer::Exact(_)) {
            return false;
        }
        let active = self.status.active;
        self.status.active = match active {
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
        let mut plan = Plan::new(Renderer::Auto);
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
}
