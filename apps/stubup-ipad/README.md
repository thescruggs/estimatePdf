# StubUp for iPad and iPhone

The same takeoff window as the desktop app, set up for a tablet and a phone. It is a separate
app (`stubup-ipad`) so the desktop app (`estimate-app`) is built and released as before.

**Where it stands.** The app is built and signed by the workflow, runs in the Simulator there
(an iPad and an iPhone, with pictures of the screen kept), and goes to TestFlight. Its
behaviour under touch is covered by tests that send it the touches a device would, with a
stand-in for the system's file picker. What only a real device shows is listed under "What to
check" below: nothing in the Simulator run can touch the screen.

## What is different on the iPad

| | Desktop | iPad |
|---|---|---|
| Drawings | Anywhere, through the system's dialogs | **Add drawings** opens the system's own picker: iCloud Drive, On My iPad, other apps' folders. What is chosen is copied into the app's folder, **On My iPad ▸ StubUp** in the Files app. PDFs can also be dropped on the window, or sent from Mail or Files with "Open in StubUp". |
| Takeoffs | A `.json` file, wherever you save it | A `.stubup` file in the app's folder, listed under **Takeoffs** (with **New takeoff** and **Save as**). Tapping one in Files or Mail opens it here. `.json` takeoffs from the desktop open too. |
| Saving | When you save | By itself, 20 seconds after a change and when you leave the app: there is no Save. A new takeoff is named `Takeoff <date>.stubup` beside its first drawing. |
| Exports | Written where you say | **Share** hands the quantities, the Accubid list or the marked-up drawings to the system's sharing sheet: Save to Files, Mail, AirDrop. |
| iCloud Drive | | Where the app is signed for it (see below), **Settings ▸ Files** keeps new takeoffs and their drawings in **iCloud Drive ▸ StubUp**, so they are on your other devices too. |
| Drawing on the sheet | The mouse | A finger, until an Apple Pencil touches the screen; from then on the pencil draws and one finger moves the sheet. **Settings ▸ Pencil and fingers** fixes it either way. |
| Moving the sheet | Scroll, middle or right drag, Space | Two fingers move and pinch-zoom it, always. One finger too, when the pencil draws or with **Select**. |
| Magnifier | Hold Shift | Rest a finger or the pencil on the sheet: it comes up clear of your hand with a cross where you are aiming. Slide to aim, lift to place. |
| Gestures | | Three fingers swept left undo, swept right redo. Two taps of a finger that is not drawing show the whole sheet, or from the whole sheet a closer look. The pencil tapped twice on its side goes to Select and back. A pencil that can be squeezed (Apple Pencil Pro) brings up the tools where it is held, unless Settings ▸ Apple Pencil has squeezing do nothing or run a shortcut. |
| Tools | A Measure menu, a Regions menu | A button each: **Line**, **Area**, **Volume**, **Cut-out**. Under the tools, a row for what the one in hand can be told: its shape, the kind of region, **Finish**. |
| Held keys | Shift, Alt, Backspace, Delete | Buttons in that row: **Straight**, **No snap**, **Undo point**, **Delete**. A keyboard attached to the iPad works as on the desktop, with the keys from Settings. |
| Scale | In the toolbar | A button showing the sheet's scale (amber when it has none) opens a window to set it and the unit. |
| A row's menu | Right-click | A **•••** button on each sheet and item. |
| Sizes | | Buttons 44 points high. Words 17 points, or smaller or larger in **Settings ▸ Words**. |
| Room | Wide toolbar | **Sheets** and **List** put the side lists away. |
| iPhone | | One row of buttons at the top that slides sideways, the tools at the bottom, the sheet between; **Sheets** and **List** come up over its lower half. Upright only. |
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

`--folder` is the app's one folder (default `~/StubUp-iPad`). Put some PDFs in it first:
there is no system picker in a window on a desktop, so **Add drawings** lists that folder and
**Share** writes into it. `--phone` makes the window the size of an iPhone. Press and hold the
mouse button on the sheet for the magnifier.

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
`build.sh ipa`; upload the `.ipa` with Transporter. The build number is the number of commits, so each upload needs a new commit (or set `STUBUP_BUILD`).

**Without a Mac:** `.github/workflows/ipad.yml` does the same on GitHub's Mac runners. It is
started by hand (Actions ▸ iPad build ▸ Run workflow) and never by a push. `sim` gives an
unsigned Simulator app and runs it on an iPad and an iPhone; `ipa` needs these repository
secrets: `IPAD_CERTIFICATE_P12` and `IPAD_PROFILE` (each base64), `IPAD_CERTIFICATE_PASSWORD`,
`IPAD_IDENTITY`, `IPAD_TEAM`.

**The Xcode it is built with.** The App Store takes only apps built with the iOS 26 SDK
(Xcode 26), and from April 2027 the iOS 27 SDK. Apps built with that one must show their
window in a *scene*, which the window library (winit 0.30) does not do: the scene's delegate
in `crates/stubup-uikit`, named in `Info.plist`, puts the library's window in the scene.

## iCloud Drive

The app offers to keep its files in iCloud Drive only when it is signed for it. `build.sh`
reads the provisioning profile: if it names an iCloud container, the app is signed to use it
and its folder shows in iCloud Drive as **StubUp**. To set that up, once:

1. developer.apple.com ▸ Identifiers ▸ **+** ▸ **iCloud Containers**: make
   `iCloud.org.thescruggs.stubup`.
2. Identifiers ▸ `org.thescruggs.stubup` ▸ tick **iCloud**, choose *Include CloudKit support*,
   **Edit** and tick that container. Save.
3. Profiles: the profile is now invalid. Open it, **Edit**, **Save**, and download it again.
4. Put the new profile in the `IPAD_PROFILE` secret (or `STUBUP_PROFILE`) and build.

What is in iCloud Drive but not yet on the device is fetched when the list of takeoffs is
opened; until it arrives it is not listed. Two devices changing one takeoff at the same time
is not handled: the system keeps both versions and shows one.

## What to check first on a real iPad

In the order that would change the most if it fails:

1. It starts and draws a sheet.
2. **Add drawings** brings up the system's picker; a PDF chosen from iCloud Drive is added and
   is then in the StubUp folder.
3. **Share ▸ Quantities** brings up the sharing sheet out of the Share button, and Save to
   Files writes the CSV.
4. A Pencil touch is told from a finger: tap with the Pencil, and a finger then moves the
   sheet instead of drawing.
5. Two fingers move and zoom the sheet smoothly; three swept left undo.
6. The keyboard comes up for text fields (the scale, names) and what is typed arrives.
7. In the Files app, a PDF's Share ▸ **Open in StubUp** adds it; tapping a `.stubup` file
   opens it. A PDF dragged in from Files beside the app (Split View) is added.
8. Nothing is hidden under the status bar or the home indicator.
9. The pencil tapped twice on its side goes to Select and back.
10. Memory on a large drawing set: it keeps 9 sharp tiles a sheet and 3 renderers
    (`Platform::tablet` in `apps/estimate-app/src/lib.rs`).
11. Leaving the app and coming back: the takeoff was saved, and the app picks up where it was
    or opens cleanly.
12. On an iPhone: the row of buttons and the row of tools slide sideways under a finger, and
    the windows (Settings, Scale, Takeoffs) fit the screen.

## Not done yet

- Pencil hover, and the squeeze of a Pencil Pro.
- VoiceOver: the window library's accessibility does not reach iOS, so the app says nothing
  to it.
- The system's text size setting is not followed: **Settings ▸ Words** stands in.
- Icons in the toolbar: the buttons are words.
- The system's menu bar (iPadOS 26) and its list of keyboard shortcuts.
- A privacy manifest (`PrivacyInfo.xcprivacy`), which the App Store asks for at review (not
  for TestFlight).
- More than one window.
- Drawings are copied into the app's folder, not opened where they are: a drawing changed in
  iCloud Drive afterwards is not seen until it is added again (or brought in as a revision).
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
| `apps/stubup-ipad/src/main.rs` | The app: the tablet set-up, its folder and its settings file. |
| `apps/stubup-ipad/ios/` | The bundle's `Info.plist` (file types, the scene), the icon, and `build.sh`. |
| `crates/stubup-uikit/` | What is said to the system itself: its file picker, its sharing sheet, the pencil's tap, files sent or dropped, the scene, iCloud Drive. The one place with `unsafe` code. |
| `apps/estimate-app/src/lib.rs` | `Platform`: what differs between a desktop and a tablet. Autosave. The narrow layout. |
| `apps/estimate-app/src/files.rs` | Every file question: `System` (what the system offers), and the app's own browser. |
| `apps/estimate-app/src/panels.rs` | The touch toolbar (`touch_panel`), the Scale and Share windows. |
| `apps/estimate-app/src/touch.rs` | Pencil and fingers, two- and three-finger gestures, the resting touch, the double tap. |
| `apps/estimate-app/tests/tablet.rs` | The tablet's and the phone's tests. |
