# D-0046 — A region may take every button of a pointer

**Status:** Accepted · 2026-12-22 · adds a sense to [D-0022](0022-pointer-senses-and-raw-touch.md) and a variant to [D-0013](0013-event-vocabulary.md)

## Context

The hosts told the primary button, and the down of the secondary one as the request for a menu. The middle button, the buttons at the side and every other release were dropped. That is right for controls. It is not enough for content in which buttons have meanings of their own: a canvas panned with the middle button, a map, a scene orbited with the right one, a view that shows another program.

The request came from a terminal, whose programs ask for all buttons, and from its text selection, which counts clicks.

## Decision

| Rule | Why |
|---|---|
| `scene.on_buttons(area, id)` offers every button of a mouse or a pen that goes down over the area as `Event::Button`, before press, drag, hold and the request for a menu | A sense like the others: opt-in, by area, the topmost one asked |
| A target that declines the down leaves it to what it would have been | An application may take the middle button and leave the others alone |
| A target that takes it holds the pointer until the last button is up, also outside the area. Nothing else hovers, presses, scrolls or drags with that pointer meanwhile | One owner per gesture ([D-0004](0004-single-event-path.md)) |
| Every `Down` taken is followed by one `Up` or one `Cancel`: focus lost, pointer lost, region gone | The target never has to guess that a button is still held |
| `count` numbers the downs that follow each other, within `Gestures::double_press` and `Gestures::slop`, both the application's | Counting needs the host's clock and the last target; how fast is a double press stays the application's to say |
| Buttons have names (`Primary`, `Secondary`, `Middle`, `Back`, `Forward`) and `Other(n)` with the system's number | The names mean the same on every system; the numbers do not |
| A button on the barrel of a pen is what the other programs of the desktop take it for: the one that asks for a menu, the middle one, or the one that goes back | A person chooses that once for every program. A desktop on Wayland says by its number which is meant, not which button it is; on Windows it is the tip put down with that button held |
| A touch is not a button | It presses, scrolls and pinches; `Render::touch` has the raw contacts |

`Event::Secondary` stays as it is: the request for a menu, on the down.

## Review when

A system reports buttons that need more than a name, such as the pressure of a pen while it draws.
