#!/bin/sh
# Build StubUp for the Mac: StubUp.app and a .dmg of it, under target/mac/. Run on a Mac with
# rustup and Apple's Command Line Tools (xcode-select --install); Xcode is not needed.
#
#   apps/estimate-app/macos/build.sh
#
# With nothing set, the app is signed for this Mac only ("ad-hoc"). On another Mac it does
# not open without being allowed by hand the first time.
#
# Optional:
#   STUBUP_ARCH       universal (default: Apple silicon and Intel), arm64 or x86_64
#   STUBUP_BUNDLE_ID  default org.thescruggs.stubup.mac
#   STUBUP_BUILD      the build number, default the number of commits: the same on any
#                     machine, and higher after each commit (TestFlight wants it to rise)
# To sign for other Macs (from your Apple Developer account):
#   STUBUP_IDENTITY   the certificate's name, as `security find-identity -v -p codesigning`
#                     prints it ("Developer ID Application: Name (ID)")
# To have Apple notarize it as well, so that it opens with no warning, set STUBUP_IDENTITY
# and one of these:
#   STUBUP_NOTARY_PROFILE  a keychain profile saved by `xcrun notarytool store-credentials`
#   STUBUP_ASC_KEY         path to an App Store Connect API key (.p8), with
#   STUBUP_ASC_KEY_ID      its key id and
#   STUBUP_ASC_ISSUER      the issuer id
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
bundle_id="${STUBUP_BUNDLE_ID:-org.thescruggs.stubup.mac}"
build="${STUBUP_BUILD:-$(git -C "$(dirname "$0")" rev-list --count HEAD 2>/dev/null || echo 1)}"
arch="${STUBUP_ARCH:-universal}"
identity="${STUBUP_IDENTITY:-}"
# The whole version, for the .dmg's name, like the other releases.
release="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$root/Cargo.toml" | head -1)"
# 0.1.0-alpha.14 -> 0.1.0: a bundle's version is three numbers.
version="$(sed -n 's/^version = "\([0-9]*\.[0-9]*\.[0-9]*\).*/\1/p' "$root/Cargo.toml" | head -1)"
export MACOSX_DEPLOYMENT_TARGET=11.0

case "$arch" in
universal) targets="aarch64-apple-darwin x86_64-apple-darwin" ;;
arm64) targets=aarch64-apple-darwin ;;
x86_64) targets=x86_64-apple-darwin ;;
*)
	echo "STUBUP_ARCH is universal, arm64 or x86_64, not $arch" >&2
	exit 2
	;;
esac

# Check the signing settings before the long build.
notarize=""
if [ -n "${STUBUP_NOTARY_PROFILE:-}" ]; then
	notarize=profile
elif [ -n "${STUBUP_ASC_KEY:-}${STUBUP_ASC_KEY_ID:-}${STUBUP_ASC_ISSUER:-}" ]; then
	: "${STUBUP_ASC_KEY:?set STUBUP_ASC_KEY (see the top of this script)}"
	: "${STUBUP_ASC_KEY_ID:?set STUBUP_ASC_KEY_ID}"
	: "${STUBUP_ASC_ISSUER:?set STUBUP_ASC_ISSUER}"
	notarize=key
fi
if [ -n "$notarize" ] && [ -z "$identity" ]; then
	echo "Notarizing needs STUBUP_IDENTITY (see the top of this script)" >&2
	exit 2
fi

# Both halves need rustup's Rust: another one found first on the PATH (Homebrew's) has only
# this Mac's own standard library.
toolchain="$(dirname "$(rustup which rustc)")"
PATH="$toolchain:$PATH"
# Some rustup installs can't find their own LLVM when a release build strips its programs
# (rust-objcopy: "Library not loaded: @rpath/libLLVM.dylib"). This says where it is.
export DYLD_FALLBACK_LIBRARY_PATH="$toolchain/../lib"

for target in $targets; do
	rustup target add "$target"
	(cd "$root" && cargo build --release --locked -p estimate-app -p estimate-cli --target "$target")
done

out="$root/target/mac"
app="$out/StubUp.app"
rm -rf "$app" "$out/dmg" "$out/StubUp.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

# The two programs, each joined into one file when there are two halves.
for name in estimate-app estimate; do
	if [ "$arch" = universal ]; then
		lipo -create "$root/target/aarch64-apple-darwin/release/$name" \
			"$root/target/x86_64-apple-darwin/release/$name" \
			-output "$app/Contents/MacOS/$name"
	else
		cp "$root/target/$targets/release/$name" "$app/Contents/MacOS/$name"
	fi
done

cp "$here/Info.plist" "$app/Contents/Info.plist"
plist() { /usr/libexec/PlistBuddy -c "$1" "$app/Contents/Info.plist"; }
plist "Set :CFBundleIdentifier $bundle_id"
plist "Set :CFBundleShortVersionString $version"
plist "Set :CFBundleVersion $build"
copyright="$(grep -m1 '^Copyright' "$root/LICENSE-MIT")"
plist "Set :NSHumanReadableCopyright '$copyright'"
plutil -lint "$app/Contents/Info.plist" >/dev/null

# The icon, from the one picture the iPad app has (a placeholder).
picture="$root/apps/stubup-ipad/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png"
mkdir -p "$out/StubUp.iconset"
for size in 16 32 128 256 512; do
	sips -z "$size" "$size" "$picture" --out "$out/StubUp.iconset/icon_${size}x$size.png" >/dev/null
	double=$((size * 2))
	sips -z "$double" "$double" "$picture" \
		--out "$out/StubUp.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$out/StubUp.iconset" -o "$app/Contents/Resources/StubUp.icns"
rm -rf "$out/StubUp.iconset"

cp "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$app/Contents/Resources/"
cp -R "$root/licenses" "$app/Contents/Resources/licenses"
# Stray Finder attributes make codesign refuse a bundle.
xattr -cr "$app"

# Signing: the command-line tool first, then the bundle around it (which signs estimate-app).
#
# With a Developer ID the app is signed for the "hardened runtime", as notarizing requires,
# and StubUp.entitlements asks for no exceptions to it: StubUp compiles no code as it runs
# (no JIT) and loads no libraries but the system's, and starting other programs (Claude Code,
# Terminal through `open`) needs none. Add one only for something seen to fail without it.
# (codesign's reader of that file is fussy: keep comments out of it.)
sign() {
	if [ -n "$identity" ]; then
		codesign --force --sign "$identity" --options runtime --timestamp \
			--entitlements "$here/StubUp.entitlements" "$@"
	else
		codesign --force --sign - "$@"
	fi
}
sign --identifier "$bundle_id.cli" "$app/Contents/MacOS/estimate"
sign "$app"
codesign --verify --deep --strict "$app"

# Send one file to Apple and wait for the answer. notarytool can end well when Apple said no,
# so the answer itself is read.
submit() {
	if [ "$notarize" = profile ]; then
		set -- "$1" --keychain-profile "$STUBUP_NOTARY_PROFILE"
	else
		set -- "$1" --key "$STUBUP_ASC_KEY" --key-id "$STUBUP_ASC_KEY_ID" \
			--issuer "$STUBUP_ASC_ISSUER"
	fi
	xcrun notarytool submit "$@" --wait --output-format json >"$out/notary.json" || true
	cat "$out/notary.json"
	echo
	status="$(plutil -extract status raw -o - "$out/notary.json" 2>/dev/null || true)"
	if [ "$status" != Accepted ]; then
		id="$(plutil -extract id raw -o - "$out/notary.json" 2>/dev/null || true)"
		if [ -n "$id" ]; then
			shift
			xcrun notarytool log "$id" "$@" >&2 || true
		fi
		echo "Apple did not notarize it" >&2
		exit 1
	fi
}
# Attach Apple's answer to the file, so that it opens on a Mac with no network.
staple() {
	if xcrun --find stapler >/dev/null 2>&1; then
		xcrun stapler staple "$1"
	else
		echo "No stapler here: $1 is notarized but not stapled (a Mac opening it asks Apple)"
	fi
}

# The app is notarized and stapled by itself first: it keeps the answer once it has been
# dragged out of the .dmg.
if [ -n "$notarize" ]; then
	ditto -c -k --keepParent "$app" "$out/notary.zip"
	submit "$out/notary.zip"
	rm -f "$out/notary.zip"
	staple "$app"
fi

# The .dmg: the app beside a link to Applications, to drag it to.
name="StubUp-$release-macos-$arch.dmg"
dmg="$out/$name"
mkdir -p "$out/dmg"
ditto "$app" "$out/dmg/StubUp.app"
ln -s /Applications "$out/dmg/Applications"
rm -f "$dmg"
hdiutil create -volname StubUp -srcfolder "$out/dmg" -fs HFS+ -format UDZO -ov "$dmg" >/dev/null
rm -rf "$out/dmg"
if [ -n "$identity" ]; then
	codesign --force --sign "$identity" --timestamp "$dmg"
fi
if [ -n "$notarize" ]; then
	submit "$dmg"
	staple "$dmg"
	rm -f "$out/notary.json"
fi
hdiutil verify "$dmg" >/dev/null
# Last, as signing and stapling change the file.
(cd "$out" && shasum -a 256 "$name" >SHA256SUMS)

echo "Built $app"
echo "Built $dmg"
cat "$out/SHA256SUMS"
if [ -z "$identity" ]; then
	echo "Signed for this Mac only. On another Mac it will not open the first time: right-click"
	echo "it and choose Open (from macOS 15: System Settings > Privacy & Security > Open Anyway)."
elif [ -z "$notarize" ]; then
	echo "Signed but not notarized: other Macs still warn the first time it is opened."
fi
