use super::{Frame, lerp, seg};
use crate::Theme;
use xen::{Element, Rect, Scene};

/// One measured character in a transfer. Positions are relative to the word centre.
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    /// Visible character, including a possible final ellipsis.
    pub ch: char,
    /// Centre relative to the centre of the text run.
    pub x: f32,
    /// Horizontal advance in logical pixels.
    pub width: f32,
}
/// Two runs of content supplied to a style, independent of how the change was requested.
/// The frame's source is the free slot and its destination the fixed selected slot.
#[derive(Clone, Copy)]
pub struct Exchange<'a> {
    /// Text departing the selected slot.
    pub outgoing: &'a [Glyph],
    /// Text about to enter it.
    pub incoming: &'a [Glyph],
    /// Containing control, for clipping and vertical alignment.
    pub bounds: Rect,
    /// Faces and foreground colours.
    pub theme: &'a Theme,
    /// Word size relative to the theme.
    pub scale: f32,
    /// Contrasting ink on the marker.
    pub on_ink: u32,
    /// Fraction of a default round trip spent reaching the free side.
    pub pickup: f32,
}
impl Exchange<'_> {
    /// The moving marker leg for the supplied fixed-seat transfer.
    pub fn travel(&self, f: Frame) -> Frame {
        if f.t < self.pickup {
            Frame {
                from: f.to,
                to: f.from,
                t: seg(f.t, 0., self.pickup),
                ..f
            }
            .endpoint()
        } else {
            Frame {
                t: seg(f.t, self.pickup, 1.),
                ..f
            }
            .endpoint()
        }
    }
    /// Carry the incoming word back on the return leg and move the old word out.
    pub fn draw<A: Copy>(&self, s: &mut Scene<A>, f: Frame, lit: Option<Rect>) {
        let p = seg(f.t, self.pickup, 1.);
        let home = f.to.x + f.to.w / 2.;
        let start = f.from.x + f.from.w / 2.;
        let cy = f.to.y + f.to.h / 2.;
        for (word, x) in [
            (self.incoming, lerp(start, home, p)),
            (self.outgoing, lerp(home, start, p)),
        ] {
            let ink = if lit.is_some_and(|r| r.contains(x, cy)) {
                self.on_ink
            } else {
                self.theme.text
            };
            for g in word {
                self.letter(s, g, x + g.x, cy, 1., ink);
            }
        }
    }
    /// Draw one measured character at a scene-space centre, with a relative size and ink.
    pub fn letter<A: Copy>(
        &self,
        s: &mut Scene<A>,
        glyph: &Glyph,
        x: f32,
        y: f32,
        size: f32,
        ink: u32,
    ) {
        let mut bytes = [0; 4];
        let text = glyph.ch.encode_utf8(&mut bytes);
        let view = Rect::new(
            x - glyph.width * size / 2.,
            y - self.bounds.h / 2.,
            self.bounds.w,
            self.bounds.h,
        );
        self.theme
            .strong_label_at(text, self.theme.text_size * self.scale * size, ink)
            .paint(s, view);
    }
}

/// Application-owned layout storage for one exchange caption. Reuses capacity when
/// composing custom controls; a switch lends its already-measured slices to styles.
#[derive(Default)]
pub struct Word {
    letters: Vec<Glyph>,
}
impl Word {
    /// Visible glyphs from the last layout, centred around x = 0.
    pub fn glyphs(&self) -> &[Glyph] {
        &self.letters
    }
    /// Measure at the theme's strong size times `scale` and the scene text scale.
    /// Shorten to `room` logical units, reserving room for `ellipsis` if clipped.
    pub fn layout<A: Copy>(
        &mut self,
        s: &Scene<A>,
        theme: &Theme,
        text: &str,
        room: f32,
        scale: f32,
        ellipsis: char,
    ) {
        let available = room.max(0.);
        let measure = |ch: char| {
            theme
                .strong_label_at(ch.encode_utf8(&mut [0; 4]), theme.text_size * scale, 0)
                .measure_in(s)
                .width
                * s.text_scale
        };
        self.letters.clear();
        let mut width = 0.;
        for ch in text.chars() {
            let own = measure(ch);
            if width + own > available {
                let dots = measure(ellipsis);
                while width + dots > available {
                    let Some(last) = self.letters.pop() else {
                        break;
                    };
                    width -= last.width;
                }
                if dots <= available {
                    self.letters.push(Glyph {
                        ch: ellipsis,
                        x: width + dots / 2.,
                        width: dots,
                    });
                    width += dots;
                }
                break;
            }
            self.letters.push(Glyph {
                ch,
                x: width + own / 2.,
                width: own,
            });
            width += own;
        }
        for letter in &mut self.letters {
            letter.x -= width / 2.;
        }
    }
}
