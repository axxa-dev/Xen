//! What outlives a frame of a scene: its paint, and what could be done in it (D-0052).
use crate::{
    Described, GradientStop, Inside, Key, Primitive, Rect, Role, Scene, Transform, Value,
    clip::{Area, Round},
    control::Hit,
    described::Name,
    layout::ScrollRegion,
    sense::Sense,
};
use std::borrow::Cow;

/// What a scene painted, as a value: kept after the frame, taken elsewhere, painted into another scene.
///
/// It is paint and nothing else. Nothing in it can be pressed, and it asks nothing of a window. What the scene
/// described goes along, without the identities.
#[derive(Clone)]
pub struct Painting {
    /// Draw operations in paint order, in the units of the scene they are from.
    pub primitives: Vec<Primitive>,
    /// UTF-8 storage for the ranges of [`Primitive::Text`].
    pub text: String,
    /// Rounded rectangles for the ranges of [`Primitive::Goo`].
    pub goo_shapes: Vec<(Rect, f32)>,
    /// Stops for the ranges of [`Primitive::Gradient`].
    pub gradient_stops: Vec<GradientStop>,
    /// The size of that scene in its own units.
    pub size: (f32, f32),
    /// System logical units to one of its units: the application zoom it was composed at.
    pub zoom: f32,
    /// What it described, parents before children.
    pub regions: Vec<Region>,
}

/// A described part of a [`Painting`].
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// The region's meaning to a reader.
    pub role: Role,
    /// Its visible part, in the units of the painting.
    pub bounds: Rect,
    /// Its state.
    pub value: Value,
    /// Index of the enclosing region.
    pub parent: Option<usize>,
    /// Inside inert content or behind a later modal layer.
    pub blocked: bool,
    /// Its name: the one it was given, or its painted labels.
    pub name: String,
}

impl Default for Painting {
    fn default() -> Self {
        Self {
            primitives: Vec::new(),
            text: String::new(),
            goo_shapes: Vec::new(),
            gradient_stops: Vec::new(),
            size: (0., 0.),
            zoom: 1.,
            regions: Vec::new(),
        }
    }
}

impl Painting {
    /// Takes what `scene` painted, in the place of what this one had. Its memory is used again.
    pub fn take<A: Copy>(&mut self, scene: &Scene<A>) {
        self.primitives.clear();
        self.primitives.extend_from_slice(&scene.primitives);
        self.text.clone_from(&scene.text);
        self.goo_shapes.clone_from(&scene.goo_shapes);
        self.gradient_stops.clone_from(&scene.gradient_stops);
        self.size = (scene.clip.w, scene.clip.h);
        self.zoom = scene.ui_scale;
        self.regions.clear();
        self.regions
            .extend(scene.described().iter().map(|one| Region {
                role: one.role,
                bounds: one.bounds,
                value: one.value,
                parent: one.parent,
                blocked: one.blocked,
                name: scene.name(one).into_owned(),
            }));
    }
}

/// What could be pressed, scrolled, held and typed in a finished frame, apart from its paint. A host that hears late of
/// what a person did looks for the target in the frame that person saw.
pub struct Interactions<A> {
    hits: Vec<(Area, Hit<A>)>,
    scrolls: Vec<ScrollRegion<A>>,
    keys: Vec<(Key, A)>,
    senses: Vec<(Area, usize, Sense<A>)>,
    windows: Vec<Inside<A>>,
    rounds: Vec<Round>,
}

impl<A> Default for Interactions<A> {
    fn default() -> Self {
        Self {
            hits: Vec::new(),
            scrolls: Vec::new(),
            keys: Vec::new(),
            senses: Vec::new(),
            windows: Vec::new(),
            rounds: Vec::new(),
        }
    }
}

impl<A: Copy> Interactions<A> {
    /// Takes those of `scene`, in the place of what this one had, for whoever may only read it, as an outlet. Its memory
    /// is used again. Who may write to the scene exchanges them without a copy ([`Scene::exchange_interactions`]).
    pub fn take(&mut self, scene: &Scene<A>) {
        fn copy<T: Copy>(to: &mut Vec<T>, from: &[T]) {
            to.clear();
            to.extend_from_slice(from);
        }
        copy(&mut self.hits, &scene.hits);
        copy(&mut self.scrolls, &scene.scrolls);
        copy(&mut self.keys, &scene.keys);
        copy(&mut self.senses, &scene.senses);
        copy(&mut self.windows, &scene.windows);
        copy(&mut self.rounds, &scene.rounds);
    }
}

impl<A: Copy + Eq> Interactions<A> {
    /// Whether a window of this name is inside, where a pointer can reach it.
    pub fn has_window(&self, id: A) -> bool {
        self.windows.iter().any(|one| one.reached && one.id == id)
    }

    /// Whether any of them, wherever it is, is for `action`: a target, a scroll region or a region that asks for more
    /// than a press. One that lies whole under a later shield ([`Scene::inert`]) is for nobody.
    pub fn offer(&self, action: A) -> bool {
        let bare = |area: &Area, later: usize| {
            let mut above = self.hits.get(later..).unwrap_or_default().iter();
            !above.any(|(shield, hit)| {
                matches!(hit, Hit::Blocked | Hit::Window) && shield.covers(area)
            })
        };
        let mut hits = self.hits.iter().enumerate();
        let mut scrolls = self.scrolls.iter().enumerate();
        let mut senses = self.senses.iter();
        hits.any(|(at, (area, hit))| {
            matches!(hit, Hit::Control(a, ..) | Hit::Pointer(a, _) if *a == action)
                && bare(area, at + 1)
        }) || scrolls.any(|(at, (area, scroll))| {
            scroll.is_some_and(|(a, ..)| a == action)
                && !self.scrolls[at + 1..]
                    .iter()
                    .any(|(shield, scroll)| scroll.is_none() && shield.covers(area))
        }) || senses.any(|(area, later, sense)| {
            matches!(
                sense,
                Sense::Wheel(a)
                    | Sense::Hover(a)
                    | Sense::Hold(a)
                    | Sense::Buttons(a)
                    | Sense::Gesture(a)
                    | Sense::Carry(a)
                    if *a == action
            ) && bare(area, *later)
        })
    }
}

impl<A: Copy> Scene<A> {
    /// Exchanges what can be done in this scene for `other`. Paint and descriptions stay.
    pub fn exchange_interactions(&mut self, other: &mut Interactions<A>) {
        std::mem::swap(&mut self.hits, &mut other.hits);
        std::mem::swap(&mut self.scrolls, &mut other.scrolls);
        std::mem::swap(&mut self.keys, &mut other.keys);
        std::mem::swap(&mut self.senses, &mut other.senses);
        std::mem::swap(&mut self.windows, &mut other.windows);
        std::mem::swap(&mut self.rounds, &mut other.rounds);
    }

    /// Paints `painting` with its top left corner at that of `area`, at its own size, cut to `area` and never
    /// stretched. A different [zoom](Painting::zoom) is evened out, so it is as large as where it came from.
    ///
    /// It is a closed group: whatever it holds, the paint after it is where and what it would have been. A group it
    /// left open is closed, and a range that points outside of its storage is left out. A backdrop blur in it reads
    /// what is under it here.
    pub fn paste(&mut self, painting: &Painting, area: Rect) {
        let scale = painting.zoom / self.ui_scale;
        let size = Rect::new(
            0.,
            0.,
            painting.size.0.min(area.w / scale),
            painting.size.1.min(area.h / scale),
        );
        let corner = Transform {
            scale,
            translation: (area.x, area.y),
        };
        self.transform(corner, |scene| {
            scene.clip(size, |scene| {
                scene.lay(Sheet {
                    primitives: &painting.primitives,
                    text: &painting.text,
                    goo_shapes: &painting.goo_shapes,
                    gradient_stops: &painting.gradient_stops,
                });
                scene.lay_regions(painting.regions.iter().map(|one| Part {
                    role: one.role,
                    bounds: one.bounds,
                    value: one.value,
                    parent: one.parent,
                    blocked: one.blocked,
                    name: Cow::Borrowed(&one.name),
                }));
            });
        });
    }

    /// Paints what is on `painting` with the mapping and the clip that are in force, as a closed group.
    pub(super) fn lay(&mut self, painting: Sheet) {
        let (text, shapes, stops) = (
            self.text.len(),
            self.goo_shapes.len(),
            self.gradient_stops.len(),
        );
        self.text.push_str(painting.text);
        self.goo_shapes.extend_from_slice(painting.goo_shapes);
        self.gradient_stops
            .extend_from_slice(painting.gradient_stops);
        let shift = |range: &std::ops::Range<usize>, by: usize| range.start + by..range.end + by;
        let held = |range: &std::ops::Range<usize>, all: usize| {
            range.start <= range.end && range.end <= all
        };
        let (outer, visible) = (self.transform, self.clip);
        let mut stage = Stage {
            map: outer,
            here: visible,
            seen: outer.rect(visible),
        };
        let mut open = 0usize;
        let mut moved = false;
        for one in painting.primitives {
            let mut one = one.clone();
            let shows = match &mut one {
                Primitive::Transform(map) => {
                    let back = map.inverse();
                    *map = Transform {
                        scale: outer.scale * map.scale,
                        translation: outer.point(map.translation),
                    };
                    // Where one cannot be undone there is nothing to see until the next.
                    let back = back.filter(|_| map.inverse().is_some());
                    stage.here = back.map_or(Rect::default(), |back| back.rect(visible));
                    stage.map = *map;
                    moved = true;
                    back.is_some()
                }
                Primitive::LayerStart | Primitive::RoundedStart { .. } => {
                    open += 1;
                    true
                }
                Primitive::LayerEnd { .. } => {
                    let closes = open > 0;
                    open -= usize::from(closes);
                    // A group nothing of which is seen is none.
                    let bare = matches!(
                        self.primitives.last(),
                        Some(Primitive::LayerStart | Primitive::RoundedStart { .. })
                    );
                    if closes && bare {
                        self.primitives.pop();
                    }
                    closes && !bare
                }
                Primitive::Image { clip, .. }
                | Primitive::Surface { clip, .. }
                | Primitive::Shape { clip, .. }
                | Primitive::Quad { clip, .. }
                | Primitive::Shadow { clip, .. }
                | Primitive::Glyphs { clip, .. }
                | Primitive::BackdropBlur { bounds: clip, .. } => stage.cut(clip),
                Primitive::Gradient {
                    clip, stops: range, ..
                } => {
                    let sound = held(range, painting.gradient_stops.len());
                    *range = shift(range, stops);
                    sound && stage.cut(clip)
                }
                Primitive::Goo { clip, range, .. } => {
                    let sound = held(range, painting.goo_shapes.len());
                    *range = shift(range, shapes);
                    sound && stage.cut(clip)
                }
                Primitive::Text { clip, range, .. } => {
                    let sound = painting.text.get(range.clone()).is_some();
                    *range = shift(range, text);
                    sound && stage.cut(clip)
                }
            };
            if shows {
                self.primitives.push(one);
            }
        }
        for _ in 0..open {
            self.primitives.push(Primitive::LayerEnd { opacity: 1. });
        }
        if moved {
            self.primitives.push(Primitive::Transform(outer));
        }
    }

    /// Describes what was described elsewhere, parents before children, with the mapping and the clip in force.
    pub(super) fn lay_regions<'a>(&mut self, regions: impl Iterator<Item = Part<'a>>) {
        let (first, enclosing) = (self.described.len(), self.described_parent);
        // One that is not seen is left out, and what it encloses belongs to what encloses it.
        let mut places: Vec<Option<usize>> = Vec::with_capacity(regions.size_hint().0);
        for one in regions {
            let parent = one
                .parent
                .and_then(|parent| places.get(parent).copied())
                .flatten()
                .or(enclosing);
            let bounds = self.visible_bounds(one.bounds);
            if bounds.w <= 0. || bounds.h <= 0. {
                places.push(parent.filter(|at| *at >= first));
                continue;
            }
            let start = self.described_names.len();
            self.described_names.push_str(&one.name);
            places.push(Some(self.described.len()));
            self.described.push(Described {
                role: one.role,
                bounds,
                target: None,
                value: one.value,
                parent,
                blocked: one.blocked || self.inert_base.is_some(),
                name: Name::Explicit(start, self.described_names.len()),
            });
        }
    }
}

/// Paint that is laid into a scene, wherever it is kept.
#[derive(Clone, Copy)]
pub(super) struct Sheet<'a> {
    pub primitives: &'a [Primitive],
    pub text: &'a str,
    pub goo_shapes: &'a [(Rect, f32)],
    pub gradient_stops: &'a [GradientStop],
}

/// A described part of it.
pub(super) struct Part<'a> {
    pub role: Role,
    pub bounds: Rect,
    pub value: Value,
    pub parent: Option<usize>,
    pub blocked: bool,
    pub name: Cow<'a, str>,
}

/// Where a painting is laid.
struct Stage {
    /// The mapping in force, from the units of what is laid to those of the scene.
    map: Transform,
    /// What is seen, in the units of what is laid and in those of the scene.
    here: Rect,
    seen: Rect,
}

impl Stage {
    /// Limits a clip to what is seen, and says whether anything is left.
    fn cut(&self, clip: &mut Rect) -> bool {
        *clip = clip.intersect(self.here);
        // A mapping that comes from far away is worked out in steps of many units, and what was cut with it stands
        // beside its place. The renderer maps it as it is mapped here, so what is not where it belongs is left out.
        let (at, seen) = (self.map.rect(*clip), self.seen);
        let beside = |from: f32, long: f32, low: f32, most: f32| {
            from < low - 0.5 || from + long > low + most + 0.5
        };
        clip.w > 0.
            && clip.h > 0.
            && !beside(at.x, at.w, seen.x, seen.w)
            && !beside(at.y, at.h, seen.y, seen.h)
    }
}
