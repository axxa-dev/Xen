# D-0033 · A backdrop read interrupts paint order

**Status:** Accepted · 2026-12-17

A blur replaces a rectangular part of what the frame has already painted. Later siblings and previous frames are never inputs. As in D-0023's software save-under model, open groups participate at full strength against their ancestors; their opacity and round masks are still due at close. A clip limits the write, not the read halo. This lets a rounded sheet blur the page before painting its own ink.

Use a device-anchored grid, optionally reduced by explicit 2× or 4× box averaging. Filter separably at five standard deviations in each direction and reconstruct bilinearly. Clamp at the framebuffer edge. At less than one reduced cell of sigma, mix with the original by squared grid sigma to avoid a snap at zero. Full quality does no reduction or extra mixing. Share fixed-point normalized weights and 8-bit channel rounding. More filtering work is a caller choice; there is no implicit quality switch or fake shadow fallback.

A swapchain need not be sampleable. Only frames with a backdrop read draw the root offscreen. Resolve the visible prefix of open layers before filtering, never sample a live attachment. Software must redraw the prefix throughout the footprint, including after merging buffer-age history. Conservative damage may reach the whole surface. Work grows with area and kernel radius, unlike D-0029 shadows.
