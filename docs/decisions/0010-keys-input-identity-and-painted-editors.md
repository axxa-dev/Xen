# D-0010 — Own key vocabulary, targeted text input, consumer-painted editors

**Status:** Accepted · 2026-12-15 · implements steps 3 and 4 of D-0004 and removes three deviations from D-0002

## Context

Three parts of the public contract still belonged to something other than XEN:

- `Render::keystroke`, `key_released` and `modifiers_changed` took winit types and existed only off Android, so the trait had a different shape per platform and every consumer imported a windowing library through XEN.
- Text edits arrived through `Render::edited(Edit)` without saying which target was edited, beside the single event path of D-0004.
- `src/terminal.rs`, `InputKind::TerminalDraft` and `InputKind::TerminalDirect` put one product's input model in the engine. `Editor` held a `terminal::Layout`, the Android host and the Java field branched on the terminal kinds.

The API changes in one step rather than retaining a compatibility layer. Each consumer owns its migration.

## Decision

| Decision | Why | Review when |
|---|---|---|
| `xen-scene` defines `Keystroke`, `KeyValue`, `NamedKey` and `Modifiers`; no windowing type crosses the public API | The contract is XEN's on every platform; the host is the only place that knows winit | A consumer needs the physical key position or key location (then add fields; `Keystroke` is `#[non_exhaustive]`) |
| `NamedKey` uses the W3C UI Events key names, a curated subset, `#[non_exhaustive]`; anything else is `KeyValue::Unidentified` | Names are a public standard, not a library's; `Debug` output is stable for consumers that parse it | A named key a consumer needs is missing |
| One list macro generates both the enum and the host mapping | The vocabulary and its translation cannot drift | — |
| `Render::key`, `key_up` and `modifiers_changed` exist on every platform with these types | A trait without `cfg`; a platform that does not produce an event simply never calls the hook | — |
| Press and release stay separate hooks | An application that only matches the key value must not act twice per keystroke | — |
| `Key` (navigation commands bound with `on_key`) keeps its name; raw values are `KeyValue` | They are different things: a command is device-neutral intent, a key value is device data | — |
| `Event::Input(Input)` carries the text family `type`, `submit`, `cancel`, `next`, `previous`, `complete`, `blur`, `dismiss` through `Render::event` | Input actions follow the same delivery path as other events (D-0004) | — |
| `Render::editor` returns the active editor together with its target identity | The engine cannot invent identity (D-0003); the application already knows which field is active | Several simultaneously active editors are needed |
| The per-kind callbacks (`activate`, `scroll`, `swipe`, `begin_drag`, `drag`, `cancel_drag`, `edited`) are removed | Two ways to receive the same input are two systems; the break happens once | — |
| `InputKind::Draft` and `InputKind::Direct` replace the terminal kinds; both are *consumer-painted* | The behavior is generic (a composer drawn into a canvas; an unbuffered key stream) and is named for what it does | — |
| `Editor` gains a public extension surface: `Placement`, `place_with`, `take_placement`, `set_caret`, `drain`, `release_pointer`, `key` | A consumer-defined input surface needs geometry, hit-testing and the raw stream, not crate-private fields | — |
| The terminal composer becomes the workspace package `xen-terminal`, built only on the public API | It is a component, not engine; being in-tree it is also a permanent external-consumer check of the extension surface | It gains a second maintainer or a release cadence of its own |
| ~~`Ime` is a public type on every platform, uninhabited off Android, so `Render::native_ime` needs no `cfg`~~ **Superseded by D-0017:** the hook returns `bool` and `Ime` is not public | Same trait shape everywhere without pretending other platforms have a bridge | — |

## Semantics

**Keystroke.** `key` is the value in the active layout with modifiers applied; `text` is the text the keystroke would insert, absent for keys that insert nothing and for chords the platform does not translate; `modifiers` are the modifiers held when the key changed; `repeat` is true for auto-repeat. Order for a press: `Render::key` → active editor → navigation commands. `Render::key_up` receives releases and nothing else consumes them. `modifiers_changed` fires on every change, including when no key reaches the application.

**Modifiers.** Four independent bits: shift, control, alt, meta. Left and right are not distinguished. Which one is the "command" modifier is application policy, not engine policy.

**Input.** `Input::Type` reports that text, selection or composition changed; the editor already holds the new state when the event arrives. `Submit`, `Cancel`, `Next`, `Previous` and `Complete` are intents the editor does not act on itself. `Blur` is sent before a press outside the editor is dispatched and when the window loses the keyboard. `Dismiss` reports that the platform keyboard closed without submitting. Every one of them is delivered as `event(target, Event::Input(..))` with the identity returned by `Render::editor`.

**Consumer-painted editors.** For `InputKind::Draft` and `InputKind::Direct` the consumer paints text, selection and caret; `Editor::paint` is not used. The platform supplies composition and committed text only, shows no field of its own and receives no pointer input for it. `Draft` retains multi-line text, inserts a line break on Shift+Enter, submits on Enter and keeps line breaks when pasting. `Direct` retains nothing: the consumer calls `Editor::drain` to take what was committed since the last call.

**Placement.** A consumer that lays text out itself installs a `Placement`: the caret rectangle (where the platform anchors its input UI), the hit region, and the byte offset nearest to a point. Without one, the editor uses the rectangle given to `paint` or `set_caret`. The engine never interprets the layout behind it.

**Layering gate.** `xen-terminal` depends on `xen-ui`; nothing in `xen-scene`, `xen-ui`, the Android bridge or the Java sources names a terminal.

## Migration

Breaking, in one step. See [the migration guide](../user/migrations/0001-d0010.md).

| Before | After |
|---|---|
| `fn activate(a)`, `scroll`, `swipe`, `begin_drag`, `drag`, `cancel_drag` | `fn event(target, Event) -> bool` |
| `fn edited(Edit)` | `Event::Input(Input)` in `event`; `Edit::Changed` is `Input::Type` |
| `fn editor() -> Option<&mut Editor>` | `fn editor() -> Option<(Self::Action, &mut Editor)>` |
| `fn keystroke(&KeyEvent, ModifiersState)` (desktop only) | `fn key(&Keystroke) -> bool` |
| `fn key_released(&KeyEvent, ModifiersState)` | `fn key_up(&Keystroke) -> bool` |
| `fn modifiers_changed(ModifiersState)` | `fn modifiers_changed(Modifiers) -> bool` |
| `xen::{KeyEvent, LogicalKey, ModifiersState}` | `xen::{Keystroke, KeyValue, Modifiers}`; `NamedKey` is XEN's |
| `InputKind::TerminalDraft`, `TerminalDirect` | `InputKind::Draft`, `Direct` |
| `xen::terminal::*` | package `xen-terminal` (`xen_terminal::*`) |

## Non-goals

- Physical key codes and key location in this step.
- Android hardware key delivery was initially missing. It has since been implemented and exercised on an emulator and a phone.
- Splitting `Render` into several traits: Rust cannot default-implement supertraits, so every application would pay boilerplate for a grouping that documentation already gives.
