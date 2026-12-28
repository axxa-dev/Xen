#[cfg(not(target_os = "android"))]
mod tracks;
#[cfg(not(target_os = "android"))]
use xen::{Backend, Renderer, WindowOptions, run_with_options};

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let backend = std::env::args()
        .nth(1)
        .as_deref()
        .map(Backend::from_name)
        .transpose()?;
    let options = WindowOptions::new("Motion lab")
        .renderer(backend.map(Renderer::Exact).unwrap_or_default())
        .software_first(std::env::var("XEN_SOFTWARE_FIRST").as_deref() != Ok("0"));
    run_with_options(options, tracks::Tracks::default())
}

#[cfg(target_os = "android")]
fn main() -> Result<(), &'static str> {
    Err("Motion lab needs a NativeActivity on Android. Launch the packaged Motion lab app instead.")
}
