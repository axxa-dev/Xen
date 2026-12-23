# D-0006 — No language of our own; semantics are expressed in Rust types

**Status:** Accepted · 2026-12-15

## Context

Slint compiles a declarative language into a flat item tree with tracked properties (`Property<T>`), lazily evaluated bindings, `callback`s, states and transitions. The compiler does what a runtime cannot: checks binding purity, resolves types across files, expands components and propagates constants. The cost: a compiler and code generators to maintain, a heap-allocated property graph, a second language for every user. Slint is distributed under GPLv3, a conditional free license and a commercial license; only ideas may be taken from it.

Freya stays in Rust but retains an element tree, diffs it by key and caches layout per node.

## Decision

| Decision | Why | Review when |
|---|---|---|
| XEN has no DSL, compiler or UI-generating macros | One language, one model of truth, zero startup cost | Proven demand for visual design or runtime loading |
| There is no reactive property graph | Recomposition is cheaper than dependency tracking at the measured scale (see D-0007) | Composition of a real scene exceeds the D-0007 budget |
| Useful semantic ideas are adopted as Rust types and conventions | Checked by the Rust compiler without an additional runtime | — |

## Ideas we adopt

| From | Idea | Form in XEN |
|---|---|---|
| Slint | Property direction (`in`, `out`) | Component parameters are inputs; its events are outputs (D-0005) |
| Slint | Declared states and transitions | `enum` in the application model + time-driven `Transition` |
| Slint | Model + virtualized repeater | `ListState`: only visible rows are composed |
| Slint | Partial rendering of changed regions | Changed regions below the scene, based on buffer age |
| Slint | One handler per callback | One winning target per event kind (D-0004) |
| Freya | The element defines its active area | The element registers any rectangles it wants |
| Freya | Capability traits | Small traits (`Element`), not one large interface |
| Freya | `on_<event>` names | Same convention (D-0004) |
| Makepad | Pass-level changed regions | Two fixed regions in the software buffer history |

## What we reject

| From | What | Why |
|---|---|---|
| Slint | Language and compiler | See decision |
| Slint | Implicit two-way bindings | State has one owner; writes happen in the handler |
| Freya | Retained tree, keyed diff, layout cached per node | Second model of truth; cost proportional to the tree |
| Freya | Closed enum without typed custom events | D-0005 |
| Freya | Full redraw, Skia dependency | D-0007 |
| GPUI | Entities, contexts, dedicated executor | The engine is not a runtime (D-0001) |

## What remains open

An optional declarative layer **outside the engine** that produces the same elements does not contradict this decision. It is not planned.
