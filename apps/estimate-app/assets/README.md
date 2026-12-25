# StubUp desktop identity

The mark is Measured Run: an orange conduit stub-up whose two ends carry white squares, like
the handles on a traced run. The brand pack it comes from, with the wordmark and the plan
artwork, is in [`docs/brand/measured-run/`](../../../docs/brand/measured-run/README.md).

- `stubup-icon.svg`: master app icon, the brand pack's `icon.svg` unchanged (charcoal
  `#202227` tile, orange `#FF7900` run, white endpoints).
- `stubup-icon-small.svg`: the same mark with a heavier run and larger endpoints, drawn for
  16 and 24 pixels so both endpoints stay visible.
- `stubup-mark.svg`: transparent symbol.
- `stubup-logo.svg`: symbol and StubUp wordmark, for dark backgrounds.
- `stubup-icon-256.png`: RGBA native-window/task-switcher icon.
- `stubup.ico`: Windows executable icon, 16, 24, 32, 48, 64, 128 and 256 pixels; 16 and 24
  come from `stubup-icon-small.svg`.
- `../macos/icon-1024.png`: the Mac icon, the master tile at 824 pixels on a transparent
  1024-pixel canvas (Apple's grid); `macos/build.sh` makes the `.icns` from it.
- `../../stubup-ipad/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png`: the iPad icon,
  the master full bleed without its rounded corners or transparency, since iPadOS rounds it.

The app's own colors are unchanged; the in-app header still draws the earlier blue mark in
`src/theme.rs`.

Colors follow Cairn's Signal dark palette: background `#090b0f`, panels `#0e1117` and
`#0f1218`, inputs `#171c24`, borders `#242b36`, text `#f5f7fa`, muted text `#a6afbd`,
accent `#009fff`, and selection `#0e2a45`.

Action icons are drawn by `src/theme.rs` on a shared 24-unit grid. They retain accessible
names, keyboard activation, disabled states, and hover descriptions. Sheet names, group
choices, keyboard bindings, and other data values remain readable text. Menus carry a
small corner marker. The desktop theme is independent of the Dark sheet setting.

The iPad design pass is deferred. Touch contexts keep the existing text controls.

To regenerate the native icons with ImageMagick (with an SVG renderer such as librsvg),
from this folder:

```sh
magick -background none stubup-icon.svg -resize 256x256 -depth 8 -define png:color-type=6 stubup-icon-256.png
for s in 16 24; do magick -background none stubup-icon-small.svg -resize ${s}x$s ico-$s.png; done
for s in 32 48 64 128 256; do magick -background none stubup-icon.svg -resize ${s}x$s ico-$s.png; done
magick ico-16.png ico-24.png ico-32.png ico-48.png ico-64.png ico-128.png ico-256.png stubup.ico && rm ico-*.png
magick -background none stubup-icon.svg -resize 824x824 -gravity center -extent 1024x1024 ../macos/icon-1024.png
sed 's/ rx="32"//' stubup-icon.svg | magick -background '#202227' - -resize 1024x1024 -flatten -alpha off \
  ../../stubup-ipad/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png
```

Windows builds embed the ICO using `winresource`; GNU builds need MinGW windres, and
MSVC builds need the Windows SDK resource compiler.
