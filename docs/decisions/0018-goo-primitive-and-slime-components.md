# D-0018 — Goo is a primitive; slime is a component drawn with it

**Status:** Accepted · 2026-12-16

## Context

The slime selector XEN inherited its names from is drawn, in its origin (Peersus `segments.rs`, and the two-way pull switch adapted there from Athena's `slime_switch.rs`), as a handful of plain shapes — one bar, twelve drops, a tendril — put through a *goo* filter: blur the shapes, then cut the blurred field at a threshold. Shapes that come close melt into one body, shapes that pull apart stay joined by a thread until it snaps. A glow of the same ink sits under the body. The choreography lasts 1150 ms (drip) and 1700 ms (pull) and lands with an elastic recoil.

What XEN carried over is the vocabulary only:

- `Slime::V1` / `Slime::V2` in `xen-scene` paint overlapping *opaque round quads* for 420 / 360 ms. Without the merge they read as one pill sliding sideways.
- `Motion::Slime` / `Motion::Swallow` are easing profiles for a single rectangle. The motion lab shows only these, under the names "Slime" and "Swallow".

On a phone, the motion lab showed the same limitation: neither “slime” nor “swallow” could merge shapes. Both names promised behavior that the engine could not draw.

Two separate problems follow. The engine lacks a primitive. And a component (a marker with drops, a switch that swallows a word) lives in the scene crate, which by contract knows primitives, not products.

## Decision

### 1. `Primitive::Goo`

| Rule | Why |
|---|---|
| A goo is a list of rounded rectangles (a circle and a capsule are the same shape with the largest radius) drawn in one opaque ink as **one merged body**. Definition, in logical pixels: `F` = Gaussian blur with standard deviation `soft` of the union coverage of the shapes; coverage = `clamp(20·F − 8, 0, 1)`. | This is the origin's filter, stated as a definition rather than as a backend feature. Close shapes merge, separating shapes thread and snap, corners soften — all from one rule |
| `halo` in `0..=1` adds, under the body, the body's coverage blurred once more (standard deviation `1.1·soft`) at that opacity, in the same ink. `0` draws none. | The glow is part of the look and cannot be composed from other primitives: every other colour in a scene is opaque |
| `Scene::goo(color, soft, halo, shapes)` with `shapes: impl IntoIterator<Item = (Rect, f32)>` (rectangle, corner radius). Shapes are stored in a frame buffer on the scene, like text; the primitive holds a range. A goo with no shape, or fully outside the clip, emits nothing. | No allocation per frame; same lifetime rule as `Primitive::Text` |
| **Same pixels on every backend.** The goo is rasterized once per frame into a coverage mask by the shared preparation step and drawn through the mask path glyphs already use. No backend has its own goo code. | The same scene for CPU and GPU. D-0002: the software rasterizer is the reference |
| **Idle is free.** A goo whose whole visual result is unchanged from the previous frame — shapes, softness, halo, ink, clip, and the scale and pixel origin it is rasterized at — is not rasterized again and produces no damage. A change of ink or clip alone may reuse the mask but damages the region; a change of scale or pixel origin rasterizes again. | D-0007. The mask depends on more than the shape list, and a stale mask or missing damage shows as wrong pixels |
| **Animation does not grow the atlas.** Masks of changing goos are transient storage reclaimed every frame; an animation never forces an atlas rebuild and never invalidates cached text. | A 1.7 s animation at 120 Hz would otherwise append some two hundred masks and trip the rebuild budget several times |
| Damage of a changing goo is the union of its previous and current bounds, where bounds include the blur and halo margin. | Partial redraw stays correct for a shape that shrinks |
| Cost is linear in mask area and in the number of shapes, and is measured as its own stage (`bench/`), not folded into text or quads. | Measure scene, raster, presentation and idle separately |

Not part of this decision: per-shape colours, gradients, translucent inks, goo as a clip for other content.

### 2. Slime leaves the scene crate

| Rule | Why |
|---|---|
| `Slime` and `SlimeState` are removed from `xen-scene`. | They are components. The scene crate knows primitives |
| `Motion::Slime` → `Motion::Squeeze`, `Motion::Swallow` → `Motion::Stretch`. | They are easing profiles for one rectangle and are named for what they do (the D-0010 naming rule). Nothing that is not slime keeps the name |
| `xen-kit` gains the slime components, built only on the public scene API (goo, quads, labels): | They are also the permanent external-consumer check of the goo primitive |
| · `Drip` — the marker alone: state plus `paint(scene, origin, target, ink, reduced)`. Leaves the old place in drops, gathers into one trembling drop between the two places, pours over the new place far edge first and lands with a recoil. 1150 ms. For component authors. | The reusable half of the origin's `segments.rs` |
| · `Segments` — a choice among a few labelled options side by side with the `Drip` marker under the chosen one; labels on the marker switch to the readable ink. Controlled: the application owns which option is chosen. | The component consumers actually use |
| · `PullSwitch` — two labelled sides; the slime rests on the chosen side and stays there. On a change it shoots a tendril to the free word, grips it, drags it in while the body gives up volume to the tendril and wobbles as it swallows; the old word leaves as bubbles and reappears on the free side. 1700 ms. | The origin's "swallow". It is a switch, not a moving marker: making it a variant of the marker would invent a second animation that never existed |
| Reduced motion snaps to the resting picture and schedules no frame. | Existing rule for motion |
| **Drip and Segments only.** A change that arrives while the slime is moving: back to where it came from → the same motion played backwards from the current instant; to a third place → the current motion finishes and the newest choice follows. The selected value itself changes at once; only the picture catches up. | The origin deferred the press until landing; a controlled component cannot refuse the application's state, but it must not teleport either |
| A slime that is entirely outside the current clip requests no frame, even mid-motion; its position is taken from the clock, so it is where it should be when it returns. | D-0007: no pixel, no frame |
| Resting pictures go through the same goo as moving ones. | No visible pop between the last moving frame and rest; it costs nothing because of the idle rule |

Stated differences from the origin, all in `PullSwitch`, all because of what the engine draws today: letters keep the origin's per-phase positions and timing and change size and ink, but are not stretched, rotated, blurred or made translucent (XEN text has no transform and no alpha); the dashed glyph outline of the incoming word is replaced by a clipped progressive reveal; the goo uses the primitive's single definition with `soft = 5`, `halo = 115/255` where the origin's pull switch cut its field at `22·F − 9` (edge at 0.409 instead of 0.400) and blurred its glow by 4 instead of 5.5.

## Consequences

- Breaking: `xen::Slime`, `xen::SlimeState` removed; two `Motion` variants renamed. Consumers that used the old marker move to `xen_kit::Drip` or `Segments`.
- The motion lab and the kit gallery show the real components; the two rectangle tracks keep their place under their new names, because the Android lifecycle check measures an interrupted `Transition` on them.
- `NOTICE` records the origin: Peersus `crates/peersus-ui/src/segments.rs` and `segments/pull.rs` at revision `032c04545657` (the latter adapted there from Athena `crates/athena-ui/src/slime_switch.rs`), Apache-2.0, choreography and constants ported to the goo primitive.
- A new primitive means every consumer of `Primitive` that matches exhaustively must handle it; in-tree that is preparation and damage only.

## Verification

**PullSwitch activation (amended 2026-12-16).** A pull is a one-shot transfer to a fixed seat, not a reversible marker. One accepted command locks further pointer and keyboard activation through the landing. No queued press, backward playback or repeated application update. An independent model correction while moving snaps to its requested state. An inward horizontal drag of at least 24 logical pixels on the free half is equivalent to a tap; inside a parent scroll region leave drag ownership to that region. Reduced motion releases the lock on the immediate resting composition.

Behaviour tests: merge and separation by distance; idle goo neither rasterizes nor damages; a long animation leaves atlas size and text cache untouched; damage covers previous and current bounds; identical software pixels through the mask path for all backends by construction, checked by the existing backend probes on a goo scene; `Drip`/`PullSwitch` end exactly on the resting picture, respect marker reversal and the single-pull lock respectively, and request no frame at rest or with reduced motion. Visual check: frame strips rendered window-free at fixed instants, looked at next to the origin's description, and the motion lab on a phone.

## Revisit when

A second component needs merged shapes in more than one ink, or measurements show the mask cost dominating a frame on a phone.
