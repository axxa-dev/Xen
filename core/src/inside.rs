//! Windows that are shown inside another (D-0056, D-0057): where a frame has them, for the host to fill in.
use crate::{
    Pointer, Primitive, Rect, Scene, Transform,
    control::Hit,
    painting::{Part, Sheet},
    sense::Sense,
};

/// A window that a frame shows inside, as it was named with [`Scene::window`] or [`Scene::mirror`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Inside<A> {
    /// Which one it is. Keep it stable across frames; equal values denote the same window.
    pub id: A,
    /// Its place in the root coordinates of the scene, hidden parts included. It begins on a whole physical pixel. A
    /// mirrored one is somewhere in it: [`Scene::window_place`].
    pub bounds: Rect,
    /// What the clips around it leave of that.
    pub seen: Rect,
    /// The size of that place, in the units of the scene and without the groups around it. One that stands here is
    /// composed for it.
    pub size: (f32, f32),
    /// How much larger than that the groups around it show it.
    pub scale: f32,
    /// Whether a pointer or the keyboard can reach it: it is not in inert content, nor behind a modal layer.
    pub reached: bool,
    /// Whether it is shown here besides where it stands.
    pub mirrored: bool,
    /// Whether an earlier place of the frame that can be reached shows it too: the Tab key stops there.
    again: bool,
    /// The primitive it is painted before, which returns to the mapping around it. None once that is discarded.
    at: Option<usize>,
    /// The region the pointer finds it by, and what was registered before it.
    hit: usize,
    scrolls: usize,
    senses: usize,
    /// What describes the part of the scene it stands in, and whether that is inert.
    parent: Option<usize>,
    inert: bool,
}

/// What [`Scene::fill`] put into a scene, for [`Scene::empty`] to take out.
pub(super) struct Filled {
    slot: usize,
    at: usize,
    added: usize,
    /// How long the other lists were before.
    text: usize,
    goo_shapes: usize,
    gradient_stops: usize,
    described: usize,
    names: usize,
    fonts: usize,
    provider: bool,
    kept: usize,
}

impl<A: Copy + Eq> Scene<A> {
    /// Show the window `id` here. It is one the application names as standing inside
    /// (`Windows::inside`): a window like any other, with a scene, input and focus of its own, that is part of this
    /// one for as long as frames show it. `area` is its place and its size; the clips and groups around it cut it,
    /// round it and scale it as they do everything else, and what is painted later lies over it.
    ///
    /// It takes the pointer wherever nothing registered later does. A wheel it has no use for, and what is carried over
    /// it and finds no place there, are this scene's to answer. It is a stop of the Tab key, which goes through what
    /// it has.
    ///
    /// A window stands in one place. Naming it again in the same frame has it there instead, and one that another window
    /// shows as well is where it was shown last. [`mirror`](Self::mirror) shows it in further places. A host that has
    /// no such window shows nothing.
    pub fn window(&mut self, id: A, area: Rect) {
        self.show_window(id, area, false);
    }

    /// Show the window `id` here as well, besides where it stands: in another window, in one that an outlet shows, or
    /// once more in this one. It may stand anywhere: on the desktop, alone or attached, inside a window, or nowhere at
    /// all.
    ///
    /// It is the same window in every place, with one scene, one caret and one state: composed once for all of them, and
    /// what is done to it in one is seen in the others. Its size is that of the place it stands in, or stood in last. It
    /// is shown here as large as it fits into `area`, in its own proportions and in the middle; what is left over is
    /// bare, and is not the window's. An `area` in its proportions leaves nothing over.
    ///
    /// Whoever is at one of its places does there what can be done at home, and types with a keyboard of their own
    /// ([`Self::window`] says how it is reached). One hand holds it at a time: while a pointer is down in it, those in
    /// its other places do nothing there. Its frame cannot be held here: what [`Self::window_drag`] and
    /// [`Self::window_resize`] say is about the place it stands in. Its [satellites](Self::satellite) are not shown.
    ///
    /// A window that would show itself, however many others are between, is not shown in the place that would close the
    /// circle.
    pub fn mirror(&mut self, id: A, area: Rect) {
        self.show_window(id, area, true);
    }

    fn show_window(&mut self, id: A, area: Rect, mirrored: bool) {
        let Some(visible) = self.area(area) else {
            return;
        };
        let map = self.current_transform();
        let whole = map.rect(area);
        // It begins on a whole pixel: its letters are as sharp here as anywhere. Unscaled, it ends where a rectangle
        // painted in its place would, so that nothing shows between the two.
        let pixels = self.ui_scale * self.system_scale;
        let edge = |at: f32| (at * pixels).round() / pixels;
        let (x, y) = (edge(whole.x), edge(whole.y));
        let size = if map.scale == 1. {
            (edge(whole.x + whole.w) - x, edge(whole.y + whole.h) - y)
        } else {
            (area.w, area.h)
        };
        let bounds = Rect::new(x, y, size.0 * map.scale, size.1 * map.scale);
        let sound = [x, y, bounds.w, bounds.h].into_iter().all(f32::is_finite);
        if !sound || bounds.w <= 0. || bounds.h <= 0. {
            return;
        }
        if !mirrored {
            self.windows
                .retain(|known| known.mirrored || known.id != id);
        }
        let shows = |known: &Inside<A>| known.reached && known.id == id;
        let again = self.windows.iter().any(shows);
        let one = Inside {
            id,
            bounds,
            seen: visible.bounds,
            size,
            scale: map.scale,
            reached: true,
            mirrored,
            again,
            at: Some(self.primitives.len()),
            hit: self.hits.len(),
            scrolls: self.scrolls.len(),
            senses: self.senses.len(),
            parent: self.described_parent,
            inert: self.inert_base.is_some(),
        };
        self.windows.push(one);
        // A group is not empty with it, and what is painted after it is where it would have been.
        self.primitives.push(Primitive::Transform(map));
        self.hits.push((visible, Hit::Window));
    }
}

impl<A> Scene<A> {
    /// The windows this frame shows inside, in paint order.
    pub fn windows(&self) -> &[Inside<A>] {
        &self.windows
    }

    /// Where the window `one` of this frame is in it, if its own scene is `inner`: its bounds in root coordinates, and
    /// how many units of this scene one of its system logical units is. `None` for a mirrored one that was never
    /// composed.
    pub fn window_place(&self, one: &Inside<A>, inner: &Self) -> Option<(Rect, f32)> {
        if !one.mirrored {
            return Some((one.bounds, one.scale / self.ui_scale));
        }
        // Outside of its own composition the clip of a scene is all of it.
        let (w, h) = (inner.clip.w * inner.ui_scale, inner.clip.h * inner.ui_scale);
        if !(w > 0. && h > 0.) {
            return None;
        }
        let within = one.bounds;
        let fits = (within.w / w).min(within.h / h);
        // Pixel by pixel if that is what it nearly is: its letters are as sharp here as where it stands.
        let pixels = self.ui_scale * self.system_scale;
        let same = inner.system_scale / pixels;
        let scale = if (fits - same).abs() * w.max(h) * pixels <= 1. {
            same
        } else {
            fits
        };
        let middle = |from: f32, there: f32, length: f32| {
            let at = from + ((there - length) * 0.5).max(0.);
            (at * pixels).round() / pixels
        };
        let (w, h) = (w * scale, h * scale);
        let (x, y) = (middle(within.x, within.w, w), middle(within.y, within.h, h));
        let bounds = Rect::new(x, y, w, h);
        let sound = [x, y, w, h, scale].into_iter().all(f32::is_finite);
        sound.then_some((bounds, scale))
    }

    /// Discards the place `slot` of [`windows`](Self::windows): there is no such window, or it cannot be shown there.
    /// For the host, before anything is [filled in](Self::fill).
    pub fn forget_window(&mut self, slot: usize) {
        self.windows.remove(slot);
    }

    /// What was registered from here on is discarded: the windows among it are still seen, and reached no more.
    pub(super) fn shut_windows(&mut self, hits: usize) {
        for one in &mut self.windows {
            one.reached &= one.hit < hits;
        }
    }

    /// The primitives from here on are discarded: the windows among them are not seen.
    pub(super) fn hide_windows(&mut self, primitives: usize) {
        for one in &mut self.windows {
            one.at = one.at.filter(|at| *at < primitives);
        }
    }

    pub(super) fn window_of(&self, hit: usize) -> Option<&Inside<A>> {
        let mut windows = self.windows.iter();
        windows.find(|one| one.reached && one.hit == hit)
    }

    /// The window the Tab key comes to at a region: once in a frame, however many places show it.
    pub(super) fn window_stop(&self, hit: usize) -> Option<&Inside<A>> {
        self.window_of(hit).filter(|one| !one.again)
    }
}

impl<A: Copy> Scene<A> {
    /// The window inside that `pointer` is in at this point: nothing registered later takes it there.
    pub fn window_at(&self, pointer: Pointer, x: f32, y: f32) -> Option<&Inside<A>> {
        if self.windows.is_empty() {
            return None;
        }
        let touch = matches!(pointer, Pointer::Touch(_));
        let mut hits = self.hits.iter().enumerate().rev();
        let (at, _) = hits.find(|(_, (area, hit))| {
            !(touch && matches!(hit, Hit::Control(_, _, false)))
                && area.contains(&self.rounds, x, y)
        })?;
        let one = self.window_of(at)?;
        // Content that has a use of its own for buttons takes them all.
        (!self.sensed_since(one.senses, x, y, |sense| matches!(sense, Sense::Buttons(_))))
            .then_some(one)
    }

    /// The window inside that is offered the wheel at this point before this scene is.
    pub fn window_wheeled_at(&self, x: f32, y: f32) -> Option<&Inside<A>> {
        let one = self.window_at(Pointer::Mouse, x, y)?;
        let scrolls = self.scrolls.get(one.scrolls..).unwrap_or_default();
        let over = scrolls
            .iter()
            .any(|(area, _)| area.contains(&self.rounds, x, y))
            || self.sensed_since(one.senses, x, y, |sense| matches!(sense, Sense::Wheel(_)));
        (!over).then_some(one)
    }

    /// The window inside that is asked before this scene is what it makes of something carried over this point.
    pub fn window_carried_at(&self, x: f32, y: f32) -> Option<&Inside<A>> {
        let covers = |at: usize| self.hits[at].0.contains(&self.rounds, x, y);
        let mut windows = self.windows.iter().rev();
        let one = windows.find(|one| one.reached && covers(one.hit))?;
        let veiled = (one.hit + 1..self.hits.len())
            .any(|at| matches!(self.hits[at].1, Hit::Blocked) && covers(at));
        let over = self.sensed_since(one.senses, x, y, |sense| matches!(sense, Sense::Carry(_)));
        (!veiled && !over).then_some(one)
    }

    fn sensed_since(&self, from: usize, x: f32, y: f32, of: impl Fn(&Sense<A>) -> bool) -> bool {
        let later = self.senses.get(from..).unwrap_or_default();
        (later.iter()).any(|(area, _, sense)| of(sense) && area.contains(&self.rounds, x, y))
    }

    /// Paints what the scene of the window `slot` of [`windows`](Self::windows) painted in its place here, until
    /// [`empty`](Self::empty) takes it out again. For the host, between a frame and its presentation.
    ///
    /// It is a closed group, cut to what is seen of it. What it leaves bare shows what is under it, unless it asked for
    /// a [backdrop](Self::window_backdrop), and its [outline](Self::window_outline) rounds its corners. With `describe`
    /// its descriptions are taken along, for somebody who reads this scene in the place of the two.
    pub fn fill(&mut self, slot: usize, inner: &Self, describe: bool) {
        let Some(one) = self.windows.get(slot).copied() else {
            return;
        };
        let (Some(at), Some((bounds, scale))) = (one.at, self.window_place(&one, inner)) else {
            return;
        };
        if describe {
            // The names point to the paint, which moves apart.
            self.preserve_names(0);
        }
        let from = self.primitives.len();
        let mut filled = Filled {
            slot,
            at,
            added: 0,
            text: self.text.len(),
            goo_shapes: self.goo_shapes.len(),
            gradient_stops: self.gradient_stops.len(),
            described: self.described.len(),
            names: self.described_names.len(),
            fonts: self.fallback_fonts.len(),
            provider: false,
            kept: self.sampling_cache_bytes,
        };
        for face in &inner.fallback_fonts {
            if self
                .fallback_fonts
                .iter()
                .all(|known| known.id() != face.id())
            {
                self.fallback_fonts.push(face.clone());
            }
        }
        if self.font_provider.is_none() && inner.font_provider.is_some() {
            self.font_provider.clone_from(&inner.font_provider);
            filled.provider = true;
        }
        self.sampling_cache_bytes = self.sampling_cache_bytes.max(inner.sampling_cache_bytes);

        let map = Transform {
            scale: scale * inner.ui_scale,
            translation: (bounds.x, bounds.y),
        };
        if let Some(back) = map.inverse() {
            let outer = (self.clip, self.transform);
            let whole = back.rect(bounds);
            self.primitives.push(Primitive::Transform(map));
            self.transform = map;
            self.clip = back.rect(one.seen).intersect(whole);
            let radii = inner.window_outline.unwrap_or_default().clamped(whole);
            let rounded = radii.0 != [0.; 4];
            if rounded {
                let rect = whole;
                self.primitives
                    .push(Primitive::RoundedStart { rect, radii });
            }
            if let Some(color) = inner.window_backdrop {
                self.quad(whole, 0., color);
            }
            self.lay(Sheet {
                primitives: &inner.primitives,
                text: &inner.text,
                goo_shapes: &inner.goo_shapes,
                gradient_stops: &inner.gradient_stops,
            });
            match self.primitives.last() {
                Some(Primitive::RoundedStart { .. }) => _ = self.primitives.pop(),
                _ if rounded => self.primitives.push(Primitive::LayerEnd { opacity: 1. }),
                _ => {}
            }
            if describe {
                let parent = std::mem::replace(&mut self.described_parent, one.parent);
                self.lay_regions(inner.described().iter().map(|region| Part {
                    role: region.role,
                    bounds: region.bounds,
                    value: region.value,
                    parent: region.parent,
                    blocked: region.blocked || one.inert || !one.reached,
                    name: inner.name(region),
                }));
                self.described_parent = parent;
            }
            (self.clip, self.transform) = outer;
        }
        filled.added = self.primitives.len() - from;
        // What was painted after its place comes after it.
        self.primitives[at..].rotate_right(filled.added);
        for later in self.windows[slot + 1..]
            .iter_mut()
            .filter_map(|one| one.at.as_mut())
        {
            *later += filled.added;
        }
        self.filled.push(filled);
    }

    /// Takes out what [`fill`](Self::fill) put in: the scene is again what its frame composed.
    pub fn empty(&mut self) {
        while let Some(filled) = self.filled.pop() {
            self.primitives.drain(filled.at..filled.at + filled.added);
            for later in self.windows[filled.slot + 1..]
                .iter_mut()
                .filter_map(|one| one.at.as_mut())
            {
                *later -= filled.added;
            }
            self.text.truncate(filled.text);
            self.goo_shapes.truncate(filled.goo_shapes);
            self.gradient_stops.truncate(filled.gradient_stops);
            self.described.truncate(filled.described);
            self.described_names.truncate(filled.names);
            self.fallback_fonts.truncate(filled.fonts);
            if filled.provider {
                self.font_provider = None;
            }
            self.sampling_cache_bytes = filled.kept;
        }
    }
}
