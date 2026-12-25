# D-0025 — Four corners, one fill

**Status:** Accepted · 2026-12-17

A corner can be square while its neighbour is round. Painting over a uniform rounded fill to restore square corners cannot work over arbitrary pictures or translucent layers. Four separate logical fills also let independently rounded clip edges disagree.

A quad therefore carries four radii clockwise from the top left. A scalar expands to four equal values. Each radius is limited to half the short side: this preserves the existing silhouette for scalar callers and keeps each corner inside its quadrant. This is not CSS proportional scaling.

Preparation rounds the outer edges once, then partitions a mixed quad at shared whole-pixel midpoints. Each visible part has the **original** outer rectangle, one radius and disjoint clipped bounds. Its opacity is applied once. Software and the common GLES/Vulkan shader already measure coverage against that rectangle. Equal radii need a single instance as before. This avoids growing the vertex stride of every glyph, image and uniform quad to carry three extra numbers. Revisit if workloads dominated by mixed corners show that the extra instances are dearer than a wider format.
