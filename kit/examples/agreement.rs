//! Run from the workspace root: cargo run -p xen-kit --release --example agreement [software|gl|vulkan|metal].
//!
//! A page on which a person agrees to something. Every text is read to its end, the button is locked until then and says
//! what is missing, and at last it is held. The kit has the three parts and knows of no agreement (D-0073): the texts,
//! their order and what follows are the application's.
#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    page::run()
}

#[cfg(not(target_os = "android"))]
mod page {
    use std::time::Duration;
    use xen::{
        Align, Backend, Element, Event, ListState, Rect, Render, Renderer, Scene, Typeface,
        WindowOptions, run_with_options,
    };
    use xen_kit::{
        Button, EndSeen, Held, HoldState, PopupPlacement, PopupSide, Scrollbar, ScrollbarState,
        Theme, Tooltip, TooltipState,
    };

    const NOTICE: &str = "What this changes\n\n\
        The add-on puts a page of its own beside the ones that are here. It reads the names of the folders you open, and \
        nothing that is in them.\n\n\
        What it cannot do\n\n\
        It has no way to the network, to your microphone or to other programs. It asks for each of them if it ever wants \
        one, and you say yes or no then.\n\n\
        If you change your mind\n\n\
        Take it out in the settings. The page goes at once, and with it everything it had written down.\n\n\
        Who made it\n\n\
        Somebody who is not the maker of this application. What they wrote was looked at by a program, not by a person.";
    const LICENCE: &str = "You may use this for anything, change it and give it to others, with or without the changes, for \
        money or for none.\n\n\
        Keep this text with every copy, so that whoever gets one knows the same.\n\n\
        It comes as it is. Nobody promises that it works, that it is fit for what you have in mind, or that it does no \
        harm. If it does, whoever wrote it owes you nothing for that, as far as the law where you live lets them say so.\n\n\
        The names of the people who wrote it are not to be used to praise something you made from it, unless they said \
        that they may.\n\n\
        If one of these sentences does not count where you live, the others still do.";
    const TOLD: Duration = Duration::from_secs(4);
    const SIZE: f32 = 15.;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Act {
        Text,
        Bar,
        Back,
        Go,
    }

    struct Text {
        title: &'static str,
        whole: &'static str,
        list: ListState,
        bar: ScrollbarState,
        read: EndSeen<&'static str>,
    }

    impl Text {
        fn new(title: &'static str, whole: &'static str) -> Self {
            Self {
                title,
                whole,
                list: ListState::default(),
                bar: ScrollbarState::default(),
                read: EndSeen::default(),
            }
        }
    }

    struct Page {
        theme: Theme,
        texts: [Text; 2],
        at: usize,
        agree: HoldState,
        tips: TooltipState<Act>,
        is_agreed: bool,
    }

    impl Page {
        fn text(&mut self, s: &mut Scene<Act>, view: Rect) {
            let theme = &self.theme;
            let text = &mut self.texts[self.at];
            theme
                .strong_label(text.title, theme.text)
                .paint(s, view.band(0., 28.));
            let panel = view.at(0., 40., view.w, view.h - 40.);
            s.quad(panel, theme.radius, theme.surface);
            let inner = panel.inset(16., 12.);
            let column = inner.at(0., 0., inner.w - 20., inner.h);
            let wrapped = match &theme.regular {
                Some(face) => face.wrap(text.whole, SIZE, column.w),
                None => text.whole.into(),
            };
            let label = theme.label(&wrapped, theme.text);
            let height = label.measure_in(s).height;
            (text.list).content(s, column, height, 40., Act::Text, |s, body| {
                label.paint(s, body)
            });
            (text.read).look(text.whole, text.list.offset() + column.h, Some(height));
            Scrollbar::new(
                Act::Bar,
                &mut text.bar,
                column.h,
                height,
                text.list.offset(),
                theme,
            )
            .named("Where in the text")
            .touch(false)
            .paint(s, inner.at(inner.w - 16., 0., 16., inner.h));
        }

        fn buttons(&mut self, s: &mut Scene<Act>, row: Rect) {
            let theme = &self.theme;
            if self.at > 0 {
                Button::new(
                    Act::Back,
                    theme.label("Back", theme.text).align(Align::Center),
                    theme,
                )
                .paint(s, row.at(0., 0., 110., row.h));
            }
            let is_last = self.at + 1 == self.texts.len();
            let is_read = self.texts[self.at].read.end();
            let is_full = self.agree.progress(s.now()) >= 1.;
            let says = match (is_last, self.agree.asks(), is_full) {
                (false, ..) => "Next",
                (true, true, _) => "Press again to agree",
                (true, _, true) => "Let go to agree",
                (true, ..) => "Hold to agree",
            };
            let go = row.at(row.w - 220., 0., 220., row.h);
            let color = match (is_read, is_last) {
                (false, _) => theme.muted,
                (true, false) => theme.on_accent,
                (true, true) => theme.text,
            };
            let button = Button::new(
                Act::Go,
                theme.label(says, color).align(Align::Center),
                theme,
            );
            let button = button.locked(!is_read);
            if is_last {
                button.held(&mut self.agree).paint(s, go);
            } else {
                button.primary().paint(s, go);
            }
            if !is_read {
                (self.tips).offer(s, Act::Go, go, "Read to the end first");
            }
        }
    }

    impl Render for Page {
        type Action = Act;

        fn render(&mut self, s: &mut Scene<Act>, view: Rect) -> Option<Duration> {
            s.quad(view, 0., self.theme.background);
            let inner = view.inset(24., 20.);
            if self.is_agreed {
                let label = self.theme.label(
                    "Agreed. What follows is the application's.",
                    self.theme.text,
                );
                label.align(Align::Center).paint(s, inner);
                return None;
            }
            self.text(s, inner.at(0., 0., inner.w, inner.h - 60.));
            self.buttons(s, inner.at(0., inner.h - 44., inner.w, 44.));
            let tip = (self.tips).finish(s, Duration::from_millis(400), Duration::ZERO);
            if let Some((anchor, text)) = tip {
                let above = PopupPlacement {
                    side: PopupSide::Above,
                    align: Align::Center,
                    gap: 6.,
                };
                Tooltip::new(anchor, text, above, (10., 6.), &self.theme).paint(s, view);
            }
            None
        }

        fn event(&mut self, on: Act, event: Event) -> bool {
            let is_last = self.at + 1 == self.texts.len();
            let text = &mut self.texts[self.at];
            match (on, event) {
                (Act::Text, Event::Scroll(by)) => return text.list.scroll(by),
                (Act::Bar, event) => {
                    let mut offset = text.list.offset();
                    let took = text.bar.handle(&event, &mut offset);
                    text.list.scroll_to(offset);
                    return took;
                }
                (Act::Back, Event::Press) => self.at -= 1,
                // Whoever presses a locked button is told why, and is not held up by anything else.
                (Act::Go, Event::Press) if !text.read.end() => self.tips.tell(Act::Go, TOLD),
                (Act::Go, _) if !text.read.end() => return false,
                (Act::Go, Event::Press) if !is_last => self.at += 1,
                (Act::Go, event) if is_last => {
                    let Some(held) = self.agree.read(&event) else {
                        return false;
                    };
                    self.is_agreed = held == Held::Done;
                }
                _ => return false,
            }
            true
        }
    }

    pub fn run() -> Result<(), String> {
        let backend = std::env::args().nth(1);
        let backend = backend.as_deref().map(Backend::from_name).transpose()?;
        let options = WindowOptions::new("Agreement")
            .renderer(backend.map(Renderer::Exact).unwrap_or_default())
            .size(560., 460.);
        let page = Page {
            theme: Theme {
                // What wraps a text has to know its letters.
                regular: Some(Typeface::new(ttf_noto_sans::REGULAR)?),
                text_size: SIZE,
                ..Theme::dark()
            },
            texts: [
                Text::new("What it does", NOTICE),
                Text::new("Licence", LICENCE),
            ],
            at: 0,
            agree: HoldState::default(),
            tips: TooltipState::default(),
            is_agreed: false,
        };
        run_with_options(options, page)
    }
}
