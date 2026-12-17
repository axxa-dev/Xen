# D-0039 — Reuse a presentation, never a redraw notification

**Status:** Accepted · 2026-12-17

A frame can change targets, the caret, the fallback font request or the next animation deadline without changing a pixel. Compose and prepare it as usual. The application and its extensions still observe the attempt. Only the transfer to the window can be omitted. `WindowOptions::present_unchanged(true)` asks for that transfer too; it does not turn the frame clock on. This is separate from the choice of GPU queue mode.

## Two sources of redraw

On Linux X11, winit's Expose handler and `Window::request_redraw` feed the same deduplicated queue. No pending bit can prove that a delivered event is *only* ours. Without a compositor the X server need not preserve obscured pixels. A tiny application edit elsewhere does not bound what must be restored.

The host therefore keeps its own application work until the end of dispatch, after winit delivers redraws. An intervening draw consumes the work; a new request during that draw survives. Every actual `RedrawRequested` wins, even when coalesced. The software renderer repairs its retained buffer by age but copies the whole buffer on such a notification. GPU renderers always transfer a complete image when they present. On this backend winit's pre-present notification schedules no frame callback.

Wayland instead uses that notification and a subsequent surface commit to request a frame callback. The callback gates the next redraw; a decoration refresh can require a commit in the same dispatch. Do not bypass this throttle or guess which redraw is dispensable. Windows and macOS likewise provide no origin tag separating native invalidation from a requested redraw. Those backends, other unverified targets and Android keep presenting. Android has a separate native loop, synchronous redraw requests and a surface lifetime independent of the model; a resume or new window still repaints. Manual `Headless` frames have no swapchain and keep their original semantics.

## Which pixels are safe?

Damage describes the difference from the preceding **preparation**, not a promise that it reached this window. Require an acknowledged image at the same physical size and effective scale. Attachment, replacement, zero size, resize, a system-scale change and occlusion transitions invalidate it. Clear the acknowledgement *before* transfer. A timeout, occlusion, error or a suboptimal acquisition cannot seed reuse. Lost/outdated textures are reconfigured and reacquired inside that draw; only a successful presentation on the replacement can seed the next one. An unchanged frame is not an acquisition probe: an unreported driver loss can first be discovered on the next required transfer.

The decision uses both damage regions, not the instance-upload count. Compare the full live surface generation even when its packed low word repeats. New pictures and glyphs append to the atlas; rebuilding its storage invalidates the image. Transient mask rewrites, paint-table edits, layers and blur dependencies can change pixels with identical vertices. Update outline and backdrop independently, including simultaneous changes. Reuse advances neither buffer age nor GPU upload cursors. The next transfer still replays resources against the last device upload.

See the [real-window and CPU probe](../development.md#unchanged-frames) for the non-composited exposure check and the independent Wayland control.
