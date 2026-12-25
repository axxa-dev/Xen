# A text edit

## Focus

Application · `Render::editor`

A field press activates the editor. Return its ID and mutable reference from the editor hook.

## Platform

Text input · `Render::native_ime`

Desktop receives window events. On Android an application may opt into the packaged native bridge.

## Edit

Editor · `xen-ui · Editor`

Text, composition and selection update before notification. A password field masks its painted text.

## Notify

Application · `Render::event`

The active target receives Event::Input(Input::Type). Read the current value; do not insert it a second time.

## Respond

Component · `xen-kit · TextField`

A field can show validation on change and save on Submit. Blur and Dismiss are not submissions.
