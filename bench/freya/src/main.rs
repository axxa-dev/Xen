#[path = "../../../examples/pulse/corpus.rs"]
mod corpus;
use freya::prelude::*;
fn main() {
    launch(LaunchConfig::new().with_window(WindowConfig::new(app)))
}
fn app() -> impl IntoElement {
    let mut on = use_state(|| false);
    let active = *on.read();
    let grid = *use_state(corpus::grid).read();
    let document = *use_state(corpus::document).read();
    let color = |on| if on { (32, 192, 96) } else { (32, 48, 64) };
    let root = rect()
        .width(Size::fill())
        .height(Size::fill())
        .on_press(move |_| *on.write() = !active);
    if let Some(document) = document {
        return root.children((0..corpus::ROWS).map(|i| {
            let (highlighted, text) = document.row(i, active);
            rect()
                .width(Size::fill())
                .height(Size::px(corpus::STEP as f32))
                .background(color(highlighted))
                .color(Color::WHITE)
                .child(
                    label()
                        .font_family("Noto Sans")
                        .font_size(corpus::FONT)
                        .text(text),
                )
        }));
    }
    let Some(corpus::Grid { width, height }) = grid else {
        return root.background(color(active));
    };
    root.children((0..720 / height).map(|y| {
        rect()
            .width(Size::px(980.))
            .height(Size::px(height as f32))
            .horizontal()
            .children((0..980 / width).map(move |x| {
                rect()
                    .width(Size::px(width as f32))
                    .height(Size::px(height as f32))
                    .background(color(active ^ ((x + y) % 2 == 1)))
            }))
    }))
}
