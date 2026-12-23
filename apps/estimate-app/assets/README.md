# StubUp desktop identity

The mark is a single 90° conduit stub-up: a horizontal run bends upward to an open end,
above a short floor datum. It is original artwork, licensed with this repository.

- `stubup-mark.svg`: transparent symbol.
- `stubup-logo.svg`: symbol and StubUp wordmark, for dark backgrounds.
- `stubup-icon.svg`: master app icon, with a rounded near-black tile.
- `stubup-icon-256.png`: RGBA native-window/task-switcher icon.
- `stubup.ico`: Windows executable icon, from 16 to 256 pixels.

Colors follow Cairn's Signal dark palette: background `#090b0f`, panels `#0e1117` and
`#0f1218`, inputs `#171c24`, borders `#242b36`, text `#f5f7fa`, muted text `#a6afbd`,
accent `#009fff`, and selection `#0e2a45`.

Action icons are drawn by `src/theme.rs` on a shared 24-unit grid. They retain accessible
names, keyboard activation, disabled states, and hover descriptions. Sheet names, group
choices, keyboard bindings, and other data values remain readable text. Menus carry a
small corner marker. The desktop theme is independent of the Dark sheet setting.

The iPad design pass is deferred. Touch contexts keep the existing text controls.

To regenerate native icons with ImageMagick:

```sh
magick -background none stubup-icon.svg -resize 256x256 -depth 8 -define png:color-type=6 stubup-icon-256.png
magick -background none stubup-icon.svg -define icon:auto-resize=256,128,64,48,32,16 stubup.ico
```

Windows builds embed the ICO using `winresource`; GNU builds need MinGW windres, and
MSVC builds need the Windows SDK resource compiler.
