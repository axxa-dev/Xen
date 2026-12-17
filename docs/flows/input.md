# A press

## Pointer up

Host · `xen-ui · input`

The host checks where the press started and ended. A release outside the control or a gesture already claimed by a drag is not an activation.

## Target

Scene · `xen-scene · Scene`

The interaction map resolves a target by kind, device and position, respecting modal shields. `Scene::pointer_target` skips a touch-transparent control for a finger both at press and at release, so a row underneath can still receive a tap. An action is a Copy + Eq value defined by the application.

## Dispatch

Application · `Render::event`

The action arrives with Event::Press. The application decides whether to handle it.

## State

Component · `xen-kit · Switch`

Switch::toggled turns the press and your current value into a new boolean. Store it in the application and return true.

## Redraw

Host · `xen-ui · Render::render`

The host requests a new frame. The next composition reads the updated value and paints the new switch position.
