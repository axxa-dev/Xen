# D-0069 — Who lays a field out paints it

**Status:** Accepted · 2026-12-27 · amends [D-0010](0010-keys-input-identity-and-painted-editors.md)

## Context

Which key sends and which begins a new line is one question. Who paints the text is another. `InputKind` answered both: an application could paint only a `Draft`, where Enter sends, or a `Direct` stream. An application that breaks the lines of a longer text itself had `Multiline` on the desktop, where the engine asks its `Placement` and paints nothing of its own, and could not have it on Android: there the platform's text view stood above what the application painted, as wide as its caret. With `Draft` in its place the keyboard had a key to send and none for a new line.

Android 16 also cuts what a field of one line holds at 5000 letters, and says nothing. Android 11 does not. Every kind but `Multiline` is such a field, so the rest of a long text was lost in the platform's copy and then in the application's.

## Decision

| Rule | Why |
|---|---|
| An editor with a `Placement` is painted by the application, of whatever kind, for as long as it has one. `Draft` and `Direct` are always its own to paint | The application that says where each letter is has painted it. It is the same on every system, and needs no new kind, no option and no question about the system |
| The kind says what Enter does and which keyboard there is, and nothing else | One name, one meaning |
| `InputKind::painted` is gone | It was the answer of the kind to a question about the field. Nobody asked it but the engine |
| On Android the platform's text view of such a field is not seen, is given no touch, and does not break lines. It stands at the caret for its keyboard | As it was for `Draft` |
| No field of the engine has a limit of its own | How much a field takes is the application's to say, in what it does with `Input::Type`. A limit nobody hears of loses what a person wrote |

A key at the beginning of a sentence is not made a capital. The platform would do that for a text somebody writes, and it would be wrong in a command line, which is a `Draft` too. It is a hint an application has to give, with others of its sort (whether words are mended, what the large key says), and is left for a decision about hints.

## Checks

- `src/editor.rs`: a field of each kind belongs to the application while it has a layout, and to the platform again without one.
- `bench/android/device.py`, I7: 6403 letters in 201 lines painted by the application, and 6000 in one line of the platform's, arrive whole. The key for a new line begins one and sends nothing. The platform's field is not seen. Seen on Android 11 (emulator) and on a phone with Android 16, with each renderer. Without the engine's part the same check ends at 5000 on the phone.

## Revisit

If an application lays a field out and wants the platform's handles and its menu above it, which are given by the text view that is not seen.
