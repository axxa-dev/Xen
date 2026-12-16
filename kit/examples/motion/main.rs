#[cfg(not(target_os = "android"))]
mod tracks;
#[cfg(not(target_os = "android"))]
use xen::{Backend, Renderer, run_with_renderer};

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let backend = std::env::args()
        .nth(1)
        .as_deref()
        .map(Backend::from_name)
        .transpose()?;
    run_with_renderer(
        "Motion lab",
        backend.map(Renderer::Exact).unwrap_or_default(),
        tracks::Tracks::default(),
    )
}

#[cfg(target_os = "android")]
fn main() -> Result<(), &'static str> {
    Err("Motion lab needs a NativeActivity on Android. Launch the packaged Motion lab app instead.")
}
