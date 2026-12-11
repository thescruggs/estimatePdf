# StubUp for iPad

The same takeoff window as the desktop app, set up for a tablet. It is a separate app
(`stubup-ipad`) so the desktop app (`estimate-app`) is built and released as before.

**Where it stands.** Everything here was written and tested on Linux. The app type-checks for
the iPad (`aarch64-apple-ios`) and its tablet behaviour is covered by tests that send it the
touches an iPad would. It has **not yet been built, signed or run on an iPad or in the
Simulator**: that needs a Mac. The steps for that are below, and the build script and the
workflow are untried.

## What is different on the iPad

| | Desktop | iPad |
|---|---|---|
| Files | Anywhere, through the system's dialogs | One folder: **On My iPad ▸ StubUp** in the Files app. Put drawings there; takeoffs and exports are written there. Chosen in the app's own browser (**File** in the toolbar). |
| Saving | When you save | By itself, 20 seconds after a change and when you leave the app. A new takeoff is named `Takeoff <date>.json` beside its first drawing. |
| Drawing on the sheet | The mouse | A finger, until an Apple Pencil touches the screen; from then on the pencil draws and one finger moves the sheet. **Settings ▸ Pencil and fingers** fixes it either way. |
| Moving the sheet | Scroll, middle or right drag, Space | Two fingers move and pinch-zoom it, always. One finger too, when the pencil draws or with **Select**. |
| Magnifier | Hold Shift | Rest a finger or the pencil on the sheet: it comes up clear of your hand with a cross where you are aiming. Slide to aim, lift to place. |
| Held keys | Shift, Alt, Backspace, Delete | Buttons in the toolbar: **Square**, **No snap**, **Undo point**, **Delete**. A keyboard attached to the iPad works as on the desktop, with the keys from Settings. |
| Room | Wide toolbar | **File** menu; **Sheets** and **List** put the side lists away. |
| Left out | | The Claude panel (Claude Code does not run on an iPad) and the popped-out list. |

A Pencil is told from a finger by its pressure: on an iPad only a Pencil reports any. This is
the one thing most in need of a real device to confirm.

## Try it on a desktop

The app runs on Linux, Windows or macOS in a window the size of an 11-inch iPad, with the mouse
standing in for the pencil. Two-finger gestures can't be tried this way; the scroll wheel
still zooms.

```sh
cargo run --release -p stubup-ipad -- --folder ~/StubUp-iPad
```

`--folder` is the app's one folder (default `~/StubUp-iPad`). Put some PDFs in it first.
Press and hold the mouse button on the sheet for the magnifier.

## Build it for an iPad (on a Mac)

You need a Mac with Xcode, `rustup`, this repository, and the PdfCraft fork checked out beside
it as `../storytold/pdfcraft` (the workspace depends on it by path).

**In the Simulator** (no Apple account needed; no Pencil there, so only fingers can be tried):

```sh
open -a Simulator        # start an iPad
apps/stubup-ipad/ios/build.sh sim
```

**On your iPad** (needs the Apple Developer Program):

1. In your developer account, make an App ID for `org.thescruggs.stubup` (or your own, in
   `STUBUP_BUNDLE_ID`), a development certificate, and a development provisioning profile
   that includes your iPad.
2. Build and sign:
   ```sh
   export STUBUP_IDENTITY="Apple Development: Your Name (XXXXXXXXXX)"
   export STUBUP_TEAM=XXXXXXXXXX
   export STUBUP_PROFILE=~/Downloads/StubUp_Dev.mobileprovision
   apps/stubup-ipad/ios/build.sh device
   ```
3. Install it with the command the script prints.

**For TestFlight:** the same with a distribution certificate and an App Store profile, and
`build.sh ipa`; upload the `.ipa` with Transporter. Each upload needs a new `STUBUP_BUILD`.

**Without a Mac:** `.github/workflows/ipad.yml` does the same on GitHub's Mac runners. It is
started by hand (Actions ▸ iPad build ▸ Run workflow) and never by a push. `sim` gives an
unsigned Simulator app; `ipa` needs these repository secrets: `IPAD_CERTIFICATE_P12` and
`IPAD_PROFILE` (each base64), `IPAD_CERTIFICATE_PASSWORD`, `IPAD_IDENTITY`, `IPAD_TEAM`.

## What to check first on a real iPad

In the order that would change the most if it fails:

1. It starts and draws a sheet (the window library's iPad support is the largest unknown).
2. A Pencil touch is told from a finger: tap with the Pencil, and a finger then moves the
   sheet instead of drawing.
3. Two fingers move and zoom the sheet smoothly.
4. The keyboard comes up for text fields (the scale, names) and what is typed arrives.
5. The StubUp folder shows in the Files app and PDFs put there are listed.
6. Nothing is hidden under the status bar or the home indicator.
7. Memory on a large drawing set: it keeps 9 sharp tiles a sheet and 3 renderers
   (`Platform::tablet` in `apps/estimate-app/src/lib.rs`).
8. Leaving the app and coming back: the takeoff was saved, and the app picks up where it was
   or opens cleanly.

## Not done yet

- Opening a PDF sent from another app (Mail, Safari) straight into StubUp: copy it into the
  folder with the Files app for now.
- The share sheet for exports: they are written to the folder.
- Pencil hover and double-tap.
- A box dragged out (Pick symbol, Regions) has no magnifier: a resting touch starts the box.
- A palm that touches the screen before the pencil does is taken for a finger moving the
  sheet, and the pencil then does nothing until both are lifted. A palm that lands after
  the pencil is ignored.
- Whether the takeoff is saved in time when the app is left depends on the app being told so
  before it is suspended; the 20-second save does not depend on it.
- The icon is a placeholder.

## Where the code is

| | |
|---|---|
| `apps/stubup-ipad/src/main.rs` | The iPad app: the tablet set-up, its folder and its settings file. |
| `apps/stubup-ipad/ios/` | The bundle's `Info.plist`, the icon, and `build.sh`. |
| `apps/estimate-app/src/lib.rs` | `Platform`: what differs between a desktop and a tablet. Autosave. |
| `apps/estimate-app/src/files.rs` | Every file question, and the app's own browser. |
| `apps/estimate-app/src/touch.rs` | Pencil and fingers, two-finger gestures, the resting touch. |
| `apps/estimate-app/tests/tablet.rs` | The tablet's tests. |
