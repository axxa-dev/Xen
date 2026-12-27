# D-0057 — One window is shown in several places at once

**Status:** Accepted · 2026-12-25 · extends [D-0056](0056-parent-and-child-windows.md) and [D-0052](0052-windows-off-the-desktop.md)

## Context

A window goes wherever a person puts it ([D-0056](0056-parent-and-child-windows.md)), also into another application ([D-0052](0052-windows-off-the-desktop.md)), and is always in one place. What people share is in several: a terminal is at home in one application, stands beside the work of a second and lies over that of a third, and whoever is at one of the three types in it and sees what the others do. A button that makes a clone of a view is the same thing with one person.

A second window composed from the same state is not that. It has a scroll, a caret, a selection and a size of its own, because these belong to a window. It is right where the places are to differ, and there already: a frame is a function of state.

## Decision

A scene can show a window in further places than the one it stands in:

```rust
fn render(&mut self, scene: &mut Scene<Hit>, view: Rect) -> Option<Duration> {
    match self.at {
        Hit::Desk => scene.window(Hit::Terminal, panel),          // it stands here
        // Lent to one application and to another, and a clone of it on this desktop.
        Hit::Lent(_) | Hit::Clone => scene.mirror(Hit::Terminal, view),
        // …
    }
    None
}
```

| Rule | Why |
|---|---|
| A window stands in one place and is mirrored in any number. The place it stands in says how large it is. A mirror shows it as large as it fits into its area, in its own proportions and in the middle | One scene has one size. Whose size that is, the application says by where it uses `Scene::window` |
| It can be mirrored wherever it stands: alone, attached, inside, in an outlet. One that stands nowhere keeps the size it had | The page it was on can close at home while others go on with it |
| It is composed once for all places, by whichever is drawn first, and each place is presented when its own system is ready | A film that three people see costs one film, and somebody slow holds up nobody |
| Whatever is done in a mirror is done to the window: the pointer, the wheel, files, what is carried over it, keys | It is the window |
| One hand holds it at a time. While a pointer is down in it in one place, the pointers and the wheels of the others do nothing there. Where no pointer is down, the last that moved is the one over it | Two hands in one selection would tear it apart |
| Everybody types. Each window the system gives a keyboard keeps the way to the one that is typed in through it, so a window can be typed in from several. It is focused for as long as one of them types in it. A key has the modifiers of the keyboard it came from, and each keyboard is told where the caret is for it | Letters of two people take turns. A held Control of one does not make a shortcut of the letter of another |
| What is copied and pasted is the clipboard of whoever does it | As in [D-0052](0052-windows-off-the-desktop.md) |
| What is meant for the person at this screen alone is not painted as long as anybody else can see the window | There is one scene, so what one sees all see |
| What a person at an outlet presses is looked for in the frame that person saw, also in a window inside | The rule of D-0052, for what is shown there now |
| Its frame cannot be held in a mirror: a strip that moves it and an edge that sizes it are pictures there | The place that would move is another one, and may be on another person's desk |
| No window shows itself, however many others are between: the place that would close the circle shows nothing | |

Nothing else had to be made for it. **A clone** is a window whose scene is a mirror. **A view lent to several applications** is an outlet for each, whose windows show the same mirror; neither the wire of `xen-lend` nor a borrower knows. The same window can be an inside page at home, be attached in the second application and lie over the third.

## How the host has it

Which window shows which is read from the scenes, and nothing of it is kept. A window has a number that grows with every composition, and a window of the system notes which numbers its last frame showed: when one is another by now, that window is presented again, and composed only if something in itself changed. Who is typed in follows in the same way from the ways the keyboards have, and is settled in one place after anything that can change it.

## Forms that were weighed

| Form | Why not |
|---|---|
| `Scene::window` in several scenes | The size would be that of whoever was drawn last |
| Several people at one outlet, or on the wire | The place at home would be another path than the lent ones, and each viewer has a size, a readiness and a keyboard |
| A copy of the pixels | Blurred at another scale, read back from the renderer, and nothing in it to press |
| A policy for how a mirror fits: covering, cutting, never larger | The area says all of it: the application knows the size of the window |
| A caret and a selection for each person | That is a document with several authors. The application has it, and can paint it |

## Limits stated, not hidden

- The satellites of a window are not seen in its mirrors. A menu of a view that is shared belongs inside it, as in every window that stands in another.
- There is one composition of an input method: a letter that somebody else types meanwhile stands before it.
- Its letters are laid out for the pixels of the place it stands in. In a mirror of another scale they are painted for that scale and stand where that layout has them.

## Revisit when

- Preparing the paint of one window for many mirrors is measured as a cost.
- Somebody has to see a window without reaching it: an area under `Scene::inert` does that now.
