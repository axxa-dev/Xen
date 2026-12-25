//! One shared input for all clients; only the backend's public widgets differ.
pub const ROWS: usize = 36;
const EDIT: usize = 16;
pub const STEP: usize = 20;
pub const FONT: f32 = 13.;

#[derive(Clone, Copy, PartialEq)]
pub enum Document {
    Edit,
    Spread,
}

pub fn document() -> Option<Document> {
    if std::env::var_os("PULSE_SPREAD").is_some() {
        Some(Document::Spread)
    } else {
        std::env::var_os("PULSE_TEXT").map(|_| Document::Edit)
    }
}

impl Document {
    pub fn row(self, index: usize, active: bool) -> (bool, &'static str) {
        match self {
            Self::Edit => (active && index == EDIT, line(index, active)),
            Self::Spread => (
                active && (index == 0 || index + 1 == ROWS),
                line(index, false),
            ),
        }
    }
}

fn line(index: usize, active: bool) -> &'static str {
    if index == EDIT {
        if active {
            "18:24:37   RUNNING    Processing item 0093 / 1024     |     frame accepted     |     updated"
        } else {
            "18:24:37   WAITING    Processing item 0092 / 1024     |     frame pending      |     paused"
        }
    } else if index.is_multiple_of(2) {
        "12:08:42   READY       Compoziție, măsurare și afișare     •     reference 083-A     |     0.125 ms"
    } else {
        "12:08:43   READY       Local cache and glyph atlas          •     reference 084-B     |     0.248 ms"
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
}
pub fn grid() -> Option<Grid> {
    std::env::var_os("PULSE_GRID").map(|v| {
        if v == "cells" {
            Grid {
                width: 7,
                height: 10,
            }
        } else {
            Grid {
                width: 49,
                height: 36,
            }
        }
    })
}
