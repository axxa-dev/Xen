## What changes

Describe the behavior before and after, and why. Link the issue or discussion if there is one.

## Contract

- Which layer does this touch: `xen-scene`, `xen-ui`, `xen-kit` or an extension crate?
- Does it change public API or a documented meaning? Name the decision in `docs/decisions/` it follows or amends, the entry in `docs/changes.json` and, when a consumer has to act, the note in `docs/user/migrations/`.
- Does it add a policy (a duration, a threshold, a size, a color)? Say what the default is and how an application replaces it.

## Verification

List the commands you ran and their results: `sh tools/gate.sh`, and `sh tools/gate.sh --demo --probes` for a visible change. Name every renderer and platform you exercised (Software, OpenGL ES, Vulkan; Wayland, X11, Android, Windows, macOS) and every one you could not.

Interaction is tested through `xen::Headless`. Visible behavior is shown with pixels from the real program, not with a passing unit test.

For a performance claim give the measurement before and after on the same hardware and renderer, with composition, preparation, raster, presentation and idle reported separately.

Do not attach private text, device identifiers, signing files or unredacted logs.
