/// Whether somebody has seen the end of something that is scrolled: terms, notes, a list of what is about to change.
///
/// The application keeps one for each such thing and calls [`look`](Self::look) in each frame that shows it. Once its end
/// was seen it stays seen, through scrolling back and any change of the window, until the thing is another one.
///
/// ```
/// use xen_kit::EndSeen;
///
/// let mut seen = EndSeen::default();
/// // Version 3 of a text that nobody has measured yet, then one of 900 units in a view of 300.
/// assert!(!seen.look(3, 300., None));
/// assert!(!seen.look(3, 300., Some(900.)));
/// assert!(seen.look(3, 900., Some(900.)));
/// // Scrolled back, it was seen all the same. Version 4 was not.
/// assert!(seen.look(3, 300., Some(900.)));
/// assert!(!seen.look(4, 300., Some(900.)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndSeen<K> {
    of: Option<K>,
    end: bool,
}

impl<K> Default for EndSeen<K> {
    fn default() -> Self {
        Self {
            of: None,
            end: false,
        }
    }
}

impl<K: PartialEq> EndSeen<K> {
    /// This much is seen, `down_to` here of a `whole` in any one unit: the lower edge of the view and the height of the
    /// text, or how many rows of a list. `None` as long as nobody has measured it. Returns whether its end was seen by now.
    ///
    /// `what` is whatever tells one text from another: a number, a version, a digest.
    pub fn look(&mut self, what: K, down_to: f32, whole: Option<f32>) -> bool {
        if self.of.as_ref() != Some(&what) {
            self.of = Some(what);
            self.end = false;
        }
        // Half a unit is what rounding makes of a position, and less than any row.
        self.end |= whole.is_some_and(|whole| down_to + 0.5 >= whole);
        self.end
    }

    /// Whether its end was seen, as of the last [`look`](Self::look).
    pub fn end(&self) -> bool {
        self.end
    }
}
