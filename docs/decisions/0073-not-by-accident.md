# D-0073 — What is not to happen by accident: held, seen to its end, locked with a reason

**Status:** Proposed · 2026-12-28 · extends [D-0016](0016-kit-surface-after-consumer-review.md) and [D-0028](0028-motion-styles.md)

## Context

Six applications want a page on which a person agrees to a licence: it is read to its end, the button is locked until then and says why, and at last it is held and not merely pressed. An application that has no extensions and no licences has no use for such a page. It has for what the page is made of: something is deleted for good, a payment is sent, a device is reset; terms or a list of changes are to be looked through; a form cannot be sent yet.

What each of these gets wrong when it is written once more, seen in the page one of the six has:

- what was read counted as unread again once the person scrolled back, or the window changed its size;
- nobody could confirm with the keyboard, because only a pointer can be held;
- the locked button said on its face what was missing and did nothing when it was pressed.

## Decision

The kit gets three things that know nothing of each other, and an example that puts them together (`kit/examples/agreement.rs`). The page itself stays with the applications: its texts, their order, what is recorded and what follows.

### A press that is held

`HoldState` is the application's, one for each such control. `Button::held(&mut state)` shows on the button how much of it was held so far, and `state.read(&event)` says what came of an event:

| `Held` | When |
|---|---|
| `Goes` | It is down. Nothing is decided |
| `Done` | It was let go over the control after it had lasted long enough, or was asked for twice by who cannot hold |
| `Short` | It was let go too early or elsewhere, or the system took it away |
| `Again` | A key pressed it. The same once more is `Done`, once a frame has shown the question and as long as `state.asks()` |

| Rule | Why |
|---|---|
| It is done when it is let go, not when the time is over | Until then a person who has second thoughts leaves the control with the pointer. Whoever holds until it is full lets go anyway |
| Leaving the control starts it over, coming back begins anew | What was held is held over the control |
| The time is that of the input, not of the frames | A slow frame neither shortens nor lengthens it |
| A key asks for the same a second time | A key that is down says nothing while it is, and a person who works with a switch or a screen reader cannot hold. Two presses with a question in between are as deliberate |

How long it lasts and how long the question stands are the application's (`HoldState::new`, `asks_for`).

### Whose end was seen

`EndSeen<K>` keeps whether somebody saw the end of what is scrolled: `look(what, down_to, whole)` in each frame that shows it. Once seen it stays seen, through scrolling back and any change of the window, until `what` is something else, which is the application's to say: a number, a version, a digest. What fits is seen at once. What nobody has measured yet (`None`) is not.

### Locked, and says why

`Button::locked(true)` looks like a disabled button and still hears: it can be pointed at, reached with the Tab key and pressed. The application knows that it is locked and answers instead of acting. `TooltipState::tell(id, lasts)` shows the reason at once, also for a finger, which points at nothing. `Description::blocked(true)` says so to who does not see it. `Button::enabled(false)` stays what it is, a control that is not there for anybody.

## Rejected

- A component `Agreement`. It would have the words, the order and the records of six applications as options, and none of a seventh.
- Extending `Event::Hold`. It opens a menu after half a second at rest, once for the window, and says nothing while it lasts.
- Reporting `Done` as soon as the time is over. It cannot be taken back any more, and what comes next lies under a finger that is still down.
- A key that is held. The repeat of a key is the system's to switch off, and some keyboards have none.

## Revisit

When described regions reach the screen readers of the systems ([D-0015](0015-described-regions-and-accessibility.md)): whether the second question is to be announced.
