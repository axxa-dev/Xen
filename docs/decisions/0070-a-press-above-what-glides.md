# D-0070 — A press above what glides is its own

**Status:** Accepted · 2026-12-27 · extends [D-0004](0004-single-event-path.md) and [D-0027](0027-scroll-axis.md)

## Context

A touch on content that glides stops it and presses nothing: whoever wants to stop a list does not mean the row that happened to run under the finger. The engine asked only what glides *under* the finger. A button that stands above the list, a bar over a page, the field of a conversation: all of them were dead for as long as the content below was in motion.

What belongs to the content cannot be read from the scene. There is no tree ([D-0001](0001-scene-composed-per-frame.md)). The order of declaration says nothing: a region is declared before its rows where regions are nested, and after them elsewhere. Neither does the clip: a button can share it with the list.

## Decision

The content is asked, the way a person would see it: **what goes with it is part of it, and what stays where it is stands above it.**

When a touch lands on a region that glides, the glide ends, and the region is given one more step of two units, the way it went. The scene is composed again. If the target under the finger, or the field that is written in, is where it was, the press goes on as any other: the target is offered a drag, is shown as pressed, and is pressed with the release. If not, the touch has stopped the content, as before. It can go on to scroll in either case.

| Rule | Why |
|---|---|
| Asked once, at the touch. Nothing is kept while content glides | A frame of a glide costs what it did |
| The step is given even if less than a unit would come next | The last of a glide goes on by fractions. Content that stands on whole units would look still, and its rows would be pressed |
| Content that is at its end moves nothing, so what is there is pressed | Nothing runs under the finger |
| A target longer than half of what is seen of the region belongs to the content | The ground of a page, a terminal, or a row longer than the window looks the same wherever the content is. Better a press that only stops than one nobody meant |
| A target that moves by itself while the content glides is part of it | It runs under the finger too |
| Mouse and pen are not asked | They press what they are on, as before |

An application can still say it outright: what is painted on `Scene::inert` stands above everything below, and a touch there does not reach the region at all.

`Scene::scroll_region(id, x, y)` gives what is seen of a region at a point and its axis. The host needed it, and it is a question of the scene like the others.

## Rejected

- **A name for things that float.** Every application would have to know of it, and each would hear of it from a button that does nothing.
- **A copy of the targets of earlier frames.** It would be made in each frame of a glide for a touch that seldom comes, and would be wrong for a button that appears because the content was scrolled.
- **Rows inside a scope of their region.** `ListState::content` has one already, and content without a scope would keep the fault.

## Checks

- `tests/glide.rs`: a button above rows, above rows declared before their region, above rows on whole units and above a ground; one that appeared with the glide; a field; rows, a row longer than the window and the ground, which only stop it; the last of a glide; content at its end; a drag that begins on the button.
- `tests/scroll_axis.rs`: a button in a strip in a page that glides is not pressed.
- `bench/android/device.py`, G6.

## Revisit

If an application's content goes on in steps longer than two units, and a touch on a part of it presses while it was meant to stop it.
