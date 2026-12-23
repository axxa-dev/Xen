# D-0007 — Performance contract

**Status:** Accepted · 2026-12-15

## Context

The stated goal is the fastest and most efficient rendering system possible. Undefined “fast” leads to local optimizations that do not show up in latency or to numbers that cannot be compared. Measured state (Linux, nested compositor at 60 Hz): dense scene of 10,080 cells, p95 input → pixel 12.97–14.22 ms versus 47.23 ms (Freya) and 53.37 ms (gpui-pre); on light scenes latency is on par with Freya, limited by the display period; CPU use over 200 switches, resident memory and idle activity are lower than both. There are no measurements of energy, GPU execution or performance on a physical phone.

## Decision

| Rule | Why | Review when |
|---|---|---|
| Work tracks what changed and what is visible | The only property that holds as scale increases | — |
| Idle means zero: no frames, no timers, no active threads | Idle activity drains the battery and generates thermal noise | — |
| No per-frame allocations in steady state | Predictable latency; no allocator spikes | A proven case where allocation is cheaper than reuse |
| One scene for all backends | Visual parity and fair CPU versus GPU comparisons | D-0002 |
| Software writes directly to the window buffer and redraws only changed regions | No intermediate copy; cost proportional to change | — |
| The GPU draws with instancing, using the same shader on GLES and Vulkan | One path to maintain, one place to optimize | A backend has a proven need for its own path |
| Text is shaped and rasterized once; the atlas is indexed by resource and parameters | Text dominates the cost of real scenes | — |
| Time drives animation, not frame count | The same motion at 60 and 120 Hz; reduced motion jumps to the destination | — |

## How to measure

1. Separate stages: composition, preparation, buffer acquisition, rasterization or GPU encoding, submission, presentation, idle.
2. Release against release, same scene, same workload for all clients compared, rotating launch order between runs.
3. Report median and p95, environment, resolution and what was not measured.
4. Instrumentation (`frame-metrics`) is inactive in external comparisons.
5. Do not extrapolate: CPU to GPU, emulator to phone, nested compositor to physical display.
6. Report failed probes as failures, including whether the cause is known.

## Budgets

These regression thresholds apply to the `bench/` workloads on the reference setup described above, not to every device.

| Metric | Budget | Workload |
|---|---|---|
| Idle | 0 ms CPU/s | No input or animation |
| p95 input → pixel, dense scene (10,080 cells, 60 Hz) | below one display period (16.7 ms) on each backend | Dense input probe |
| p95 input → pixel, light scenes | no more than 5% worse than the best baseline | Light input probe |
| Resident memory, software, dense scene | below 32 MiB | Dense scene (15.34 MiB observed) |

Reject a change that exceeds a budget unless the change explicitly revises the budget and explains why.

## Non-goals

- Effects requiring a full redraw every frame (global blur, implicit offscreen layers).
- Unmeasured “just in case” optimizations.
