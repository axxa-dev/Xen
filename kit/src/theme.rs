use xen::{Label, Rect, Scene, Typeface};

/// Opaque RGB colors, logical dimensions and optional faces borrowed for one composition.
/// Derive themes with struct update syntax from [`Theme::dark`] or [`Theme::light`]; new fields may be added.
#[derive(Clone, Debug)]
pub struct Theme {
    /// Page color behind panels and controls.
    pub background: u32,
    /// Fill of a panel such as a dialog.
    pub surface: u32,
    /// Outline of a dialog panel or an unfocused text field.
    pub border: u32,
    /// Resting fill of a neutral control or text field.
    pub control: u32,
    /// Fill of a neutral control under the pointer.
    pub hover: u32,
    /// Transient fill while a neutral control is pressed.
    pub pressed: u32,
    /// Normal foreground for text and the editing caret.
    pub text: u32,
    /// Secondary text such as a field placeholder.
    pub muted: u32,
    /// Primary button, active switch and filled slider track color.
    pub accent: u32,
    /// Foreground on the accent fill, including the active switch thumb.
    pub on_accent: u32,
    /// Hover fill for accent controls and selected items.
    pub accent_hover: u32,
    /// Transient pressed fill for accent controls and selected items.
    pub accent_pressed: u32,
    /// Resting fill of a selected tab or selectable list row.
    pub selected: u32,
    /// Foreground for a selected tab or caller-painted selected row.
    pub on_selected: u32,
    /// Highlight behind selected editor text, which retains its normal foreground.
    pub selection: u32,
    /// Outline color for keyboard focus or an active text field.
    pub focus: u32,
    /// Fill of a disabled button unless the button is bare.
    pub disabled: u32,
    /// Corner radius in logical units for rounded panels and controls.
    pub radius: f32,
    /// Outline thickness in logical units, also used to inset a switch thumb.
    pub stroke: f32,
    /// Base label and field text size before the scene's text scale.
    pub text_size: f32,
    /// Shared regular face for labels and editors, or `None` for the frame's font chain.
    pub regular: Option<Typeface>,
    /// Preferred face for strong labels, falling back to [`Theme::regular`].
    pub strong: Option<Typeface>,
}

impl Theme {
    /// Return the dark starting palette with no explicit typefaces.
    pub const fn dark() -> Self {
        Self {
            background: 0x111827,
            surface: 0x111827,
            border: 0xa8bad0,
            control: 0x26354a,
            hover: 0x33465f,
            pressed: 0x425976,
            text: 0xf2f6ff,
            muted: 0xa8bad0,
            accent: 0x69e1c4,
            on_accent: 0x0b2f2c,
            accent_hover: 0x8febd4,
            accent_pressed: 0x4cc4a8,
            selected: 0x69e1c4,
            on_selected: 0x0b2f2c,
            selection: 0x425976,
            focus: 0xf7cb75,
            disabled: 0x394659,
            radius: 10.,
            stroke: 2.,
            text_size: 16.,
            regular: None,
            strong: None,
        }
    }

    /// Return the light starting palette with no explicit typefaces.
    pub const fn light() -> Self {
        Self {
            background: 0xf1f5fa,
            surface: 0xf1f5fa,
            border: 0x4e637b,
            control: 0xdce6f1,
            hover: 0xccdbea,
            pressed: 0xb9cde0,
            text: 0x142238,
            muted: 0x4e637b,
            accent: 0x086e62,
            on_accent: 0xffffff,
            accent_hover: 0x087d70,
            accent_pressed: 0x05564e,
            selected: 0x086e62,
            on_selected: 0xffffff,
            selection: 0xb9cde0,
            focus: 0x994700,
            disabled: 0xe6ecf2,
            radius: 10.,
            stroke: 2.,
            text_size: 16.,
            regular: None,
            strong: None,
        }
    }

    /// Make a label in `color` at [`Theme::text_size`], using the regular face or the frame chain.
    pub fn label<'a>(&'a self, text: &'a str, color: u32) -> Label<'a> {
        self.label_at(text, self.text_size, color)
    }
    pub(crate) fn label_at<'a>(&'a self, text: &'a str, size: f32, color: u32) -> Label<'a> {
        match &self.regular {
            Some(face) => face.label(text, size, color),
            None => Label::new(text, size, color),
        }
    }

    /// Make a label in `color` at [`Theme::text_size`], preferring the strong face, then regular, then the bold frame chain.
    pub fn strong_label<'a>(&'a self, text: &'a str, color: u32) -> Label<'a> {
        self.strong_label_at(text, self.text_size, color)
    }
    pub(crate) fn strong_label_at<'a>(&'a self, text: &'a str, size: f32, color: u32) -> Label<'a> {
        match self.strong.as_ref().or(self.regular.as_ref()) {
            Some(face) => face.label(text, size, color),
            None => Label::new(text, size, color).bold(),
        }
    }

    pub(crate) fn panel<A: Copy>(
        &self,
        s: &mut Scene<A>,
        r: Rect,
        radius: f32,
        fill: u32,
        outline: Option<u32>,
    ) {
        if let Some(color) = outline {
            s.quad(r, radius, color);
            s.quad(
                r.inset(self.stroke, self.stroke),
                radius - self.stroke,
                fill,
            );
        } else {
            s.quad(r, radius, fill);
        }
    }

    pub(crate) fn control<A: Copy + Eq>(
        &self,
        s: &mut Scene<A>,
        r: Rect,
        radius: f32,
        id: A,
        accent_fill: Option<u32>,
    ) {
        self.control_surface(s, r, radius, id, accent_fill);
        s.control(r, id);
    }

    pub(crate) fn control_surface<A: Copy + Eq>(
        &self,
        s: &mut Scene<A>,
        r: Rect,
        radius: f32,
        id: A,
        accent_fill: Option<u32>,
    ) {
        let fill = match (
            accent_fill,
            s.feedback.pressed == Some(id),
            s.feedback.hovered == Some(id),
        ) {
            (Some(_), true, _) => self.accent_pressed,
            (Some(_), _, true) => self.accent_hover,
            (Some(fill), _, _) => fill,
            (None, true, _) => self.pressed,
            (None, _, true) => self.hover,
            (None, _, _) => self.control,
        };
        let outline = (s.feedback.focused == Some(id)).then_some(self.focus);
        self.panel(s, r, radius, fill, outline);
    }
}
