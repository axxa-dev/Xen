# A frame

## Compose

Application · `Render::render`

The app paints elements into one scene. Controls register only the regions that need input. A frame deadline is optional.

## Commands

Scene · `xen-scene · Primitive`

Quad, Text, Image and Goo retain paint order and their clips. The scene clock is shared across the frame.

## Prepare

Raster · `xen-ui · Raster::prepare`

Resolve text runs, reuse the glyph atlas, and turn merged shapes into coverage masks. Mark the regions that changed.

## Draw

Renderer · `Software · OpenGl · Vulkan · Metal`

The CPU uses prepared instances directly. OpenGL ES, Vulkan and Metal upload changed regions and use the same GPU shader.

## Present

Surface · `xen-ui · host`

Present on the selected surface. Without another deadline or redraw request, the host waits for input.
