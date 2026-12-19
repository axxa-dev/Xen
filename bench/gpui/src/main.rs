#[path = "../../../examples/pulse/corpus.rs"]
mod corpus;
use gpui::{prelude::*, *};
struct Pulse {
    on: bool,
    grid: Option<corpus::Grid>,
    document: Option<corpus::Document>,
}
impl Render for Pulse {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = |on| rgb(if on { 0x20c060 } else { 0x203040 });
        let root = div()
            .id("pulse")
            .size_full()
            .on_click(cx.listener(|this, _, _, cx| {
                this.on = !this.on;
                cx.notify();
            }));
        if let Some(document) = self.document {
            let active = self.on;
            return root
                .flex()
                .flex_col()
                .font_family("Noto Sans")
                .text_size(px(corpus::FONT))
                .line_height(px(corpus::STEP as f32))
                .text_color(rgb(0xffffff))
                .children((0..corpus::ROWS).map(|i| {
                    let (highlighted, text) = document.row(i, active);
                    div()
                        .w_full()
                        .h(px(corpus::STEP as f32))
                        .bg(color(highlighted))
                        .child(text)
                }));
        }
        let Some(corpus::Grid { width, height }) = self.grid else {
            return root.bg(color(self.on));
        };
        let on = self.on;
        root.flex().flex_col().children((0..720 / height).map(|y| {
            div()
                .flex()
                .flex_row()
                .w(px(980.))
                .h(px(height as f32))
                .children((0..980 / width).map(move |x| {
                    div()
                        .w(px(width as f32))
                        .h(px(height as f32))
                        .bg(color(on ^ ((x + y) % 2 == 1)))
                }))
        }))
    }
}
fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.open_window(WindowOptions::default(), |_, cx| {
            cx.new(|_| Pulse {
                on: false,
                grid: corpus::grid(),
                document: corpus::document(),
            })
        })
        .detach();
        cx.activate(true);
    })
}
