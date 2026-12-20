use xen::{Backend, Renderer};

#[test]
fn no_renderer_selection_means_automatic_selection() {
    assert_eq!(Renderer::default(), Renderer::Auto);
}

#[test]
fn a_bad_backend_name_cannot_become_a_successful_default() {
    const CPU: Result<Backend, &str> = Backend::from_name("software");
    assert_eq!(CPU, Ok(Backend::Software));
    assert_eq!(Backend::from_name("gl"), Ok(Backend::OpenGl));
    assert_eq!(Backend::from_name("vulkan"), Ok(Backend::Vulkan));
    assert_eq!(Backend::from_name("metal"), Ok(Backend::Metal));
    for value in ["", "auto", "vulkan ", "softwar", "Metal"] {
        assert!(Backend::from_name(value).is_err());
    }
}
