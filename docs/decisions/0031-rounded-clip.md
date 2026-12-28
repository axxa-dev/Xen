# D-0031 · A rounded clip masks the composed group

**Status:** Accepted · 2026-12-17

A round viewport is an intersection, not four opaque patches over its children. Retain the rectangular clip for culling and list virtualization. Keep the uncut box and four D-0025 radii in a linked frame arena for spatial queries. A point must satisfy all ancestors; a shield cannot block through a cut corner.

Use D-0023's ordered layer boundaries. Only the closing composite sees the edge, so stacking opaque children cannot fill antialiased pixels twice. At a nested edge, use the minimum coverage among active clips divided by the coverage still due from parents (zero outside). Repeating a clip is idempotent. Ordinary rectangular clipping allocates no layer. Rounded groups cost a bounded save and corner restore in software and a reusable texture per active layer depth plus one composite on GPU. Parameter changes participate explicitly in damage (D-0029).
