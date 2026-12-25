//! What crosses: a scene's paint, whole or as a difference from a numbered one, and input.
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, Read, Write};
use xen::{Primitive, Radii, Rect, Scene, Transform};

type Box4 = [f32; 4];
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Item {
    Quad {
        rect: Box4,
        radii: Box4,
        color: u32,
        opacity: f32,
        clip: Box4,
    },
    Text {
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        ligatures: bool,
        weight: u16,
        slant: f32,
        color: u32,
        clip: Box4,
        text: String,
    },
    Map {
        scale: f32,
        by: (f32, f32),
    },
    Layer,
    Rounded {
        rect: Box4,
        radii: Box4,
    },
    End {
        opacity: f32,
    },
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Op {
    Keep(u32),
    Skip(u32),
    New(Vec<Item>),
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Frame {
    pub revision: u32,
    pub base: u32,
    pub answered: u32,
    pub size: (f32, f32),
    pub ops: Vec<Op>,
    pub count: u32,
    pub sum: u64,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Input {
    Press(f32, f32),
    Move(f32, f32),
    Release(f32, f32),
    Leave(f32, f32),
    Wheel(f32, f32, f32),
    Secondary(f32, f32),
    Text(String),
    Flood(u32),
    Size(u32, u32, f32),
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum ToLender {
    Input { seq: u32, input: Input },
    Want { have: u32 },
    Resend,
    End,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum ToBorrower {
    Frame(Frame),
    Same {
        answered: u32,
        revision: u32,
        sum: u64,
    },
    Log(Vec<String>),
    Cost([u64; 2]),
}

fn four(r: Rect) -> Box4 {
    [r.x, r.y, r.w, r.h]
}
fn rect([x, y, w, h]: Box4) -> Rect {
    Rect::new(x, y, w, h)
}

/// The paint of a scene, each piece standing for itself.
pub fn items<A>(scene: &Scene<A>) -> Vec<Item> {
    scene
        .primitives
        .iter()
        .map(|one| match one {
            Primitive::Quad {
                rect,
                radii,
                color,
                opacity,
                clip,
            } => Item::Quad {
                rect: four(*rect),
                radii: radii.0,
                color: *color,
                opacity: *opacity,
                clip: four(*clip),
            },
            Primitive::Text {
                x,
                y,
                size,
                bold,
                typeface: None,
                ligatures,
                weight,
                slant,
                range,
                color,
                clip,
            } => Item::Text {
                x: *x,
                y: *y,
                size: *size,
                bold: *bold,
                ligatures: *ligatures,
                weight: *weight,
                slant: *slant,
                color: *color,
                clip: four(*clip),
                text: scene.text[range.clone()].to_owned(),
            },
            Primitive::Transform(map) => Item::Map {
                scale: map.scale,
                by: map.translation,
            },
            Primitive::LayerStart => Item::Layer,
            Primitive::RoundedStart { rect, radii } => Item::Rounded {
                rect: four(*rect),
                radii: radii.0,
            },
            Primitive::LayerEnd { opacity } => Item::End { opacity: *opacity },
            _ => panic!("the trial does not know this kind"),
        })
        .collect()
}
pub fn hash(item: &Item) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(&postcard::to_stdvec(item).unwrap());
    hasher.finish()
}
pub fn sum(hashes: impl Iterator<Item = u64>) -> u64 {
    hashes.fold(0xcbf2_9ce4_8422_2325, |all, one| {
        (all ^ one).wrapping_mul(0x100_0000_01b3).rotate_left(23)
    })
}
/// What to do to the old list to get the new one.
pub fn difference(old: &[u64], new: &[u64], items: &[Item]) -> Vec<Op> {
    let mut ops = Vec::new();
    let (mut from, mut at) = (0, 0);
    while at < new.len() {
        if from < old.len() && old[from] == new[at] {
            let same = old[from..]
                .iter()
                .zip(&new[at..])
                .take_while(|(a, b)| a == b)
                .count();
            ops.push(Op::Keep(same as u32));
            (from, at) = (from + same, at + same);
            continue;
        }
        // The next place where both go on together, looked for nearby.
        let near = (1..200).find_map(|sum| {
            (0..=sum).find_map(|a| {
                let b = sum - a;
                (from + a < old.len() && at + b < new.len() && old[from + a] == new[at + b])
                    .then_some((a, b))
            })
        });
        let (skip, add) = near.unwrap_or((old.len() - from, new.len() - at));
        if skip > 0 {
            ops.push(Op::Skip(skip as u32));
        }
        if add > 0 {
            ops.push(Op::New(items[at..at + add].to_vec()));
        }
        (from, at) = (from + skip, at + add);
    }
    ops
}
/// Every number is one that can be drawn, and every group is closed.
fn sound(items: &[Item]) -> bool {
    let number = |v: f32| v.is_finite() && v.abs() <= 1e6;
    let place = |r: &Box4| r.iter().all(|v| number(*v)) && r[2] >= 0. && r[3] >= 0.;
    let share = |v: f32| (0. ..=1.).contains(&v);
    let mut depth = 0u32;
    items.iter().all(|item| match item {
        Item::Quad {
            rect,
            radii,
            opacity,
            clip,
            ..
        } => {
            place(rect)
                && place(clip)
                && radii.iter().all(|v| number(*v) && *v >= 0.)
                && share(*opacity)
        }
        Item::Text {
            x,
            y,
            size,
            slant,
            clip,
            text,
            ..
        } => {
            number(*x)
                && number(*y)
                && (0. ..=512.).contains(size)
                && slant.abs() <= 45.
                && place(clip)
                && text.len() <= 65_536
        }
        Item::Map { scale, by } => (1e-3..=1e3).contains(scale) && number(by.0) && number(by.1),
        Item::Layer => {
            depth += 1;
            depth <= 32
        }
        Item::Rounded { rect, radii } => {
            depth += 1;
            depth <= 32 && place(rect) && radii.iter().all(|v| number(*v) && *v >= 0.)
        }
        Item::End { opacity } => {
            share(*opacity) && depth.checked_sub(1).map(|left| depth = left).is_some()
        }
    }) && depth == 0
}

/// A lent picture as whoever shows it has it: always a whole one.
#[derive(Default)]
pub struct Kept {
    pub revision: u32,
    pub size: (f32, f32),
    pub items: Vec<Item>,
    hashes: Vec<u64>,
}
impl Kept {
    pub fn sum(&self) -> u64 {
        sum(self.hashes.iter().copied())
    }
    /// Take the next one, or say why it is not the next one and keep what there is.
    pub fn take(&mut self, frame: Frame) -> Result<(), &'static str> {
        if frame.base != self.revision && frame.base != 0 {
            return Err("it is a difference from another picture");
        }
        if frame.count > 200_000 {
            return Err("too much");
        }
        let (old, old_hashes): (&[Item], &[u64]) = if frame.base == 0 {
            (&[], &[])
        } else {
            (&self.items, &self.hashes)
        };
        let (mut items, mut hashes, mut from) = (
            Vec::with_capacity(frame.count as usize),
            Vec::with_capacity(frame.count as usize),
            0usize,
        );
        for op in frame.ops {
            match op {
                Op::Keep(n) => {
                    let to = from
                        .checked_add(n as usize)
                        .filter(|to| *to <= old.len())
                        .ok_or("it keeps what is not there")?;
                    items.extend_from_slice(&old[from..to]);
                    hashes.extend_from_slice(&old_hashes[from..to]);
                    from = to;
                }
                Op::Skip(n) => {
                    from = from
                        .checked_add(n as usize)
                        .filter(|to| *to <= old.len())
                        .ok_or("it leaves out what is not there")?
                }
                Op::New(new) => {
                    hashes.extend(new.iter().map(hash));
                    items.extend(new);
                }
            }
            if items.len() > frame.count as usize {
                return Err("more than it says");
            }
        }
        if items.len() != frame.count as usize || sum(hashes.iter().copied()) != frame.sum {
            return Err("it is not what was drawn");
        }
        if !sound(&items) {
            return Err("it cannot be drawn");
        }
        (self.revision, self.size, self.items, self.hashes) =
            (frame.revision, frame.size, items, hashes);
        Ok(())
    }
    /// Draw it as a group of its own, inside `area` and nowhere else.
    pub fn paint<A: Copy + Eq>(&self, scene: &mut Scene<A>, area: Rect) {
        scene.clip(area, |scene| {
            scene.transform(
                Transform {
                    scale: 1.,
                    translation: (area.x, area.y),
                },
                |scene| {
                    let base = scene.current_transform();
                    let whole = base.rect(scene.visible(Rect::new(0., 0., area.w, area.h)));
                    let mut visible = base.inverse().unwrap().rect(whole);
                    for item in &self.items {
                        match item {
                            Item::Quad {
                                rect: r,
                                radii,
                                color,
                                opacity,
                                clip,
                            } => scene.primitives.push(Primitive::Quad {
                                rect: rect(*r),
                                radii: Radii(*radii),
                                color: *color,
                                opacity: *opacity,
                                clip: rect(*clip).intersect(visible),
                            }),
                            Item::Text {
                                x,
                                y,
                                size,
                                bold,
                                ligatures,
                                weight,
                                slant,
                                color,
                                clip,
                                text,
                            } => {
                                let start = scene.text.len();
                                scene.text.push_str(text);
                                let range = start..scene.text.len();
                                scene.primitives.push(Primitive::Text {
                                    x: *x,
                                    y: *y,
                                    size: *size,
                                    bold: *bold,
                                    typeface: None,
                                    ligatures: *ligatures,
                                    weight: *weight,
                                    slant: *slant,
                                    range,
                                    color: *color,
                                    clip: rect(*clip).intersect(visible),
                                });
                            }
                            Item::Map { scale, by } => {
                                let map = Transform {
                                    scale: base.scale * scale,
                                    translation: base.point(*by),
                                };
                                visible = map.inverse().unwrap().rect(whole);
                                scene.primitives.push(Primitive::Transform(map));
                            }
                            Item::Layer => scene.primitives.push(Primitive::LayerStart),
                            Item::Rounded { rect: r, radii } => {
                                scene.primitives.push(Primitive::RoundedStart {
                                    rect: rect(*r),
                                    radii: Radii(*radii),
                                })
                            }
                            Item::End { opacity } => scene
                                .primitives
                                .push(Primitive::LayerEnd { opacity: *opacity }),
                        }
                    }
                },
            )
        });
    }
}

pub fn send<T: Serialize>(to: &mut impl Write, value: &T) -> io::Result<usize> {
    let bytes = postcard::to_stdvec(value).map_err(io::Error::other)?;
    to.write_all(&(bytes.len() as u32).to_le_bytes())?;
    to.write_all(&bytes)?;
    to.flush()?;
    Ok(bytes.len() + 4)
}
pub fn receive_raw(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let mut bytes = vec![0; (u32::from_le_bytes(length) as usize).min(32 << 20)];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}
