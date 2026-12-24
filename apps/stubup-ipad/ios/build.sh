#!/bin/sh
# Build StubUp for iPad into an app bundle. Run on a Mac with Xcode and rustup.
#
#   ios/build.sh sim       the simulator on this Mac; installs and starts it if one is booted
#   ios/build.sh device    an iPad; needs the signing settings below
#   ios/build.sh ipa       a signed .ipa to upload to TestFlight (App Store profile)
#
# Signing, for `device` and `ipa` (from your Apple Developer account):
#   STUBUP_IDENTITY   the certificate's name, as `security find-identity -v -p codesigning`
#                     prints it ("Apple Development: Name (ID)" or "Apple Distribution: ...")
#   STUBUP_PROFILE    path to the provisioning profile (.mobileprovision) for the bundle id
#   STUBUP_TEAM       the ten-character Team ID
# Optional:
#   STUBUP_BUNDLE_ID  default org.thescruggs.stubup
#   STUBUP_BUILD      the build number, default the number of commits: the same on any
#                     machine, and higher after each commit (TestFlight wants it to rise)
#
# NOT YET RUN ON A MAC: written from the documentation, on Linux. Expect to adjust it.
set -eu

kind="${1:-sim}"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
bundle_id="${STUBUP_BUNDLE_ID:-org.thescruggs.stubup}"
build="${STUBUP_BUILD:-$(git -C "$(dirname "$0")" rev-list --count HEAD 2>/dev/null || echo 1)}"
# 0.1.0-alpha.14 -> 0.1.0: an App Store version is three numbers.
version="$(sed -n 's/^version = "\([0-9]*\.[0-9]*\.[0-9]*\).*/\1/p' "$root/Cargo.toml" | head -1)"

case "$kind" in
sim)
	case "$(uname -m)" in
	arm64) target=aarch64-apple-ios-sim ;;
	*) target=x86_64-apple-ios ;;
	esac
	platform=iphonesimulator
	;;
device | ipa)
	target=aarch64-apple-ios
	platform=iphoneos
	: "${STUBUP_IDENTITY:?set STUBUP_IDENTITY (see the top of this script)}"
	: "${STUBUP_PROFILE:?set STUBUP_PROFILE}"
	: "${STUBUP_TEAM:?set STUBUP_TEAM}"
	;;
*)
	echo "usage: $0 sim|device|ipa" >&2
	exit 2
	;;
esac

rustup target add "$target"
(cd "$root" && cargo build --release --locked -p stubup-ipad --target "$target")

out="$root/target/ipad/$kind"
app="$out/StubUp.app"
rm -rf "$out"
mkdir -p "$app"
cp "$root/target/$target/release/stubup-ipad" "$app/stubup-ipad"
cp "$here/Info.plist" "$app/Info.plist"
plist() { /usr/libexec/PlistBuddy -c "$1" "$app/Info.plist"; }
plist "Set :CFBundleIdentifier $bundle_id"
plist "Set :CFBundleShortVersionString $version"
plist "Set :CFBundleVersion $build"

# The icon: compiled into the bundle, and its entries merged into Info.plist.
xcrun actool "$here/Assets.xcassets" --compile "$app" --platform "$platform" \
	--minimum-deployment-target 16.0 --app-icon AppIcon \
	--target-device iphone --target-device ipad \
	--output-partial-info-plist "$out/icon.plist" >/dev/null
plist "Merge $out/icon.plist"

# What Xcode writes into a bundle it builds, and an upload to the App Store is checked for.
plist "Add :CFBundleSupportedPlatforms array"
if [ "$platform" = iphoneos ]; then
	plist "Add :CFBundleSupportedPlatforms:0 string iPhoneOS"
else
	plist "Add :CFBundleSupportedPlatforms:0 string iPhoneSimulator"
fi
sdk_version="$(xcrun --sdk "$platform" --show-sdk-version)"
# The App Store refuses an upload built with an older SDK than this (error 90725).
if [ "$kind" = ipa ] && [ "${sdk_version%%.*}" -lt 26 ]; then
	echo "The iOS SDK here is $sdk_version: an upload to the App Store needs 26 or later (Xcode 26)" >&2
	exit 1
fi
sdk_build="$(xcrun --sdk "$platform" --show-sdk-build-version)"
xcode="$(xcodebuild -version | sed -n 's/^Xcode \([0-9]*\)\.\([0-9]*\).*/\1\2/p')"
xcode_build="$(xcodebuild -version | sed -n 's/^Build version //p')"
plist "Add :DTPlatformName string $platform"
plist "Add :DTPlatformVersion string $sdk_version"
plist "Add :DTPlatformBuild string $sdk_build"
plist "Add :DTSDKName string $platform$sdk_version"
plist "Add :DTSDKBuild string $sdk_build"
plist "Add :DTXcode string ${xcode}0"
plist "Add :DTXcodeBuild string $xcode_build"
plist "Add :DTCompiler string com.apple.compilers.llvm.clang.1_0"
plist "Add :BuildMachineOSBuild string $(sw_vers -buildVersion)"

cp "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$app/"
cp -R "$root/licenses" "$app/licenses"

if [ "$kind" = sim ]; then
	echo "Built $app"
	if xcrun simctl list devices booted | grep -q Booted; then
		xcrun simctl install booted "$app"
		xcrun simctl launch booted "$bundle_id"
	else
		echo "Start an iPad in the Simulator app, then:"
		echo "  xcrun simctl install booted '$app' && xcrun simctl launch booted $bundle_id"
	fi
	exit 0
fi

# Signed for a real iPad.
cp "$STUBUP_PROFILE" "$app/embedded.mobileprovision"
debuggable=true
cloud_environment=Development
if [ "$kind" = ipa ]; then
	debuggable=false
	cloud_environment=Production
fi
# iCloud Drive, where the provisioning profile gives the app a container there (the iCloud
# capability on the App ID, with iCloud Documents and a container): the app is signed to use
# it, and its folder shows in iCloud Drive under the app's name. Without one the app keeps
# its files on the device only, and does not offer iCloud Drive.
security cms -D -i "$STUBUP_PROFILE" >"$out/profile.plist" 2>/dev/null || true
container="$(/usr/libexec/PlistBuddy -c \
	"Print :Entitlements:com.apple.developer.icloud-container-identifiers:0" \
	"$out/profile.plist" 2>/dev/null || true)"
cloud=""
case "$container" in
iCloud.*\**) echo "The profile's iCloud container is not one container: iCloud Drive left out" ;;
iCloud.*)
	echo "iCloud Drive: $container"
	plist "Add :NSUbiquitousContainers dict"
	plist "Add :NSUbiquitousContainers:$container dict"
	plist "Add :NSUbiquitousContainers:$container:NSUbiquitousContainerIsDocumentScopePublic bool true"
	plist "Add :NSUbiquitousContainers:$container:NSUbiquitousContainerName string StubUp"
	plist "Add :NSUbiquitousContainers:$container:NSUbiquitousContainerSupportedFolderLevels string Any"
	cloud="	<key>com.apple.developer.icloud-container-identifiers</key>
	<array>
		<string>$container</string>
	</array>
	<key>com.apple.developer.ubiquity-container-identifiers</key>
	<array>
		<string>$container</string>
	</array>
	<key>com.apple.developer.icloud-services</key>
	<array>
		<string>CloudDocuments</string>
	</array>
	<key>com.apple.developer.icloud-container-environment</key>
	<string>$cloud_environment</string>"
	;;
*) echo "No iCloud container in the profile: files are kept on the device only" ;;
esac
cat >"$out/entitlements.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>application-identifier</key>
	<string>$STUBUP_TEAM.$bundle_id</string>
	<key>com.apple.developer.team-identifier</key>
	<string>$STUBUP_TEAM</string>
	<key>get-task-allow</key>
	<$debuggable/>
$cloud
</dict>
</plist>
PLIST
plutil -lint "$out/entitlements.plist" >/dev/null
codesign --force --sign "$STUBUP_IDENTITY" --entitlements "$out/entitlements.plist" \
	--timestamp=none "$app"
codesign --verify --deep --strict "$app"

if [ "$kind" = device ]; then
	echo "Built and signed $app"
	echo "With the iPad connected and trusted:"
	echo "  xcrun devicectl device install app --device <name or id> '$app'"
	echo "  (xcrun devicectl list devices shows them)"
	exit 0
fi

mkdir -p "$out/Payload"
cp -R "$app" "$out/Payload/"
(cd "$out" && zip -qry StubUp.ipa Payload)
echo "Built $out/StubUp.ipa"
echo "Upload it with Transporter (from the Mac App Store), or:"
echo "  xcrun altool --upload-app -f '$out/StubUp.ipa' -t ios --apiKey <key id> --apiIssuer <issuer id>"
