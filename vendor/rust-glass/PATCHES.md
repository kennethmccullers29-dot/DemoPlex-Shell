# Changes to rust-glass 0.4.0

A copy of https://crates.io/crates/rust-glass (MIT or Apache-2.0) that can make see-through
windows, for the Acrylic side bar. Tests were left out. Search for `PATCH`:

- `Options::transparent` creates the window without a redirection bitmap and presents through
  DirectComposition (DirectX 12).
- The scene has a real alpha channel, which is kept up to the window.
- `Context::clear_color` may be see-through. Its color is what glass assumes behind it.
- The two large glass shaders are compiled at their first use, for a faster start on DirectX.
- `HostCommand::Paste` pastes from a menu.
- `Cursor::ResizeVertical`.
- `Theme::text_on`: buttons get dark text on a light accent color.
- `Key::F`, of which only F2, F3, F5 and F12 are sent.
- `TextEdit::plain` draws no field, and `TextEdit::select` starts with a selection.
- `Context::gpu` and `Context::add_texture`: shows a texture that other code draws, such as Servo.
- `App::window_event` sees raw events first, and `App::woken` can skip a frame.
- `App::window_created` comes before the graphics start and gets the context, so that WebView2 starts at the same time.
- `tooltip` and `modal` store that they are shown, as `tooltip-shown` and `modal-shown`.
- `TextEngine::set_family` picks the font of the interface.
- `Context::has_focus`.
- `TextEdit::pane` is a large field that the app scrolls, and `Context::put_text` puts a text into a field. Ctrl+Home and Ctrl+End go to the ends
  of a text.
- A pointer that comes back to the pixel where it left the window can click there (winit 0.30 reports no position then).
- `Cursor::Other`, and `wgpu` is exported.
- `Stage` with `Context::stage` and `Context::empty`: shows the frames elsewhere while the window is empty, for
  animations that are larger than the window. `Gpu` is exported for it.
- `Ui::ghost`: something that fades out is only drawn, and what is behind it can be clicked.
- `Ui::blue` and `Painter::blue`: pictures are drawn in shades of blue.
- The window hides before the program tidies up at its end.

Drop this folder and `[patch.crates-io]` in `Cargo.toml` once a release can do the same.
