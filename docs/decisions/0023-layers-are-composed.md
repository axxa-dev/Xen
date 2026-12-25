# D-0023 — A layer is composed as a whole

**Status:** Accepted · 2026-12-17

`Scene::veil` gives one quad an opacity. A consumer that fades a card (a panel, text on it, a picture, a live surface) had to give each primitive its own opacity, where that was possible at all: text, pictures and surfaces have none. Where it was possible the result was wrong in a way a person sees: half-way through a fade the panel shows through the text that lies on it.

## Decision

`Scene::opacity(opacity, |scene| …)` paints its content as one layer and composes the finished layer over what was painted before it. Inside the layer everything keeps its full strength against everything else in the layer; the layer as a whole lets what is under it show through. Layers nest. Any primitive can be in a layer, present and future, because a layer is a property of the order of painting and not of a primitive.

- `opacity >= 1` paints directly: no layer exists in the frame, and it costs nothing.
- `opacity <= 0` paints nothing. Targets, wheel regions and descriptions registered inside stay, as for any content an application paints: what should not be pressed is left out of the frame by the application.
- A scene carries a layer as `Primitive::LayerStart … Primitive::LayerEnd { opacity }`.

## How each presenter composes

One definition, two mechanisms, the same pixels.

- **Software** (desktop, Android, `Headless::pixels`): the pixels under the layer's bounds are kept aside, the layer is painted over them at full strength, and each pixel is then mixed with what was kept. For coverage `c` of the layer's content and opacity `a` this is `under + a·c·(content − under)`, which is the definition of composing the layer. Only the layer's part of the region being repainted is kept, so a fading layer costs two extra passes over its own bounds and nothing elsewhere.
- **Vulkan and OpenGL ES**: the layer is drawn on a clear texture the size of the window, which leaves premultiplied colour and coverage in it; the pass that continues the frame first draws that texture over the layer's bounds scaled by the opacity. One texture per depth of nesting is kept and reused by every layer of that depth.

`examples/layers.rs` shows four cards at four opacities with a nested layer in each. The composed output of the software, Vulkan and OpenGL ES presenters was read back from a compositor (Weston 15 with Xwayland) at five points of each card: the twenty values are identical across the three presenters and match the definition (`raster` tests pin the same numbers in process).

## Damage

The instance that ends a layer carries its opacity and the bounds of its content. A layer whose content and opacity did not change damages nothing; a changed opacity damages exactly those bounds. Repainting any region that crosses a layer keeps and mixes only that region's part of it.

## Non-goals

- Blend modes other than normal composition.
- An opacity per primitive kind. `veil` stays for the single quad, where it is cheaper than a layer.
- Layers as retained objects: a layer lives for one frame, like everything else in a scene.
