# D-0034 · An application may supply the last face

**Status:** Accepted · 2026-12-17

A frame can name its primary face and list fallback resources (D-0011). A finite list is a poor way to predict the scripts in text supplied by somebody else. Searching the machine inside the engine, on the other hand, would make a picture depend on its host and put file access on the rendering path by default.

Keep the frame chain. After a miss only, ask an optional, application-owned `FontProvider` for the missing scalar. Keep both answers and misses across frames, bounded by the owner. A provider denotes a stable mapping: changing it means installing a new identity. A shaped line still records the missing character, not the answer. Measurement and preparation use the same lookup, and a prepared run depends on the provider identity as well as the ordered faces. A collection member has its own identity but can share the collection bytes.

This extends the **resource** port of D-0024: a reader producing a host resource such as a `Typeface` may depend on `xen-ui`, just as a reader producing a shape depends on `xen-scene`. Neither depends on the reader. Discovery, family preferences and the choice of eligible faces live in the optional package or in the application.

Indexing every outline at startup penalizes even an application whose text is fully covered. Deferring the same whole operation to the first missing character would stall a frame. Instead, construct the callback without inspecting faces. Walk ranked candidates on demand, retaining only reached faces’ compact Unicode coverage. A native charset filter may skip impossible matches but must not reorder the remaining ones. Limit newly inspected faces per lookup, with an application override. The ceiling is not a time guarantee.

A budget stop is not a missing character. Freeze `Pending` in that scene until reset so layout and paint agree, then try the affected run again on a requested frame. Cache final misses as before. No worker, timer or new frame is needed for a settled provider.

This is outline substitution, not shaping a paragraph again with mixed faces. Revisit for script runs, bidirectional layout or a colour-glyph atlas, not for individual platform font names.
