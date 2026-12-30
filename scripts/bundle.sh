#!/bin/bash
# Builds Inner Word as a signed macOS app and a compressed disk image, notarised by Apple
# when this Mac holds the team's Developer ID.
#
#   scripts/bundle.sh                 native architecture
#   scripts/bundle.sh --universal     arm64 + x86_64 in one binary (lipo)
#   scripts/bundle.sh --no-smoke-test skip launching the bundled app (headless machines)
#   scripts/bundle.sh --developer-id  fail unless the Developer ID below is in the keychain
#   scripts/bundle.sh --adhoc         sign ad hoc and do not notarise, whatever the keychain has
#   scripts/bundle.sh --no-notarize   sign with the Developer ID but do not send it to Apple
#   scripts/bundle.sh --third-party-licenses
#                                     only make THIRD-PARTY-LICENSES.txt again (needs
#                                     cargo-about: cargo binstall cargo-about)
#
# Output (replaced on every run):
#   dist/Inner Word.app
#   dist/Inner-Word-<version>-<arm64|x86_64|universal>.dmg
# INNER_WORD_DIST_DIR=<dir> writes both there instead of dist/ (a trial build that must not
# replace the images of a release with the same version number).
#
# The bundle holds two executables: the app (Contents/MacOS/inner-word) and the command
# line tool for agents (Contents/MacOS/innerword, the binary of crates/innerword-cli), built from
# the same commit so they always have the same version. Agents call the tool by its path
# inside the bundle; nothing is installed outside it.
#
# Signing. When the keychain holds the Developer ID of BasalBit GmbH (team 679U5BD77D; the
# identity below), both executables are signed with it, with the hardened runtime and a
# secure timestamp; the app is then sent to Apple's notary service (xcrun notarytool, the
# credentials of the keychain profile INNER_WORD_NOTARY_PROFILE, "innerword-notary" unless
# set, INNER_WORD_NOTARY_KEYCHAIN for a keychain other than the login one, and
# INNER_WORD_NOTARY_TIMEOUT for how long to wait for Apple's answer, 45m unless set), its ticket
# stapled to it, and the disk image is signed, notarised and stapled the same way, so the
# app opens without a warning, also offline. Without that identity (another Mac, a runner
# of GitHub Actions without the certificate) the app is signed with the ad-hoc identity
# ("-"), which Apple Silicon requires to run code at all, and is not notarised: recipients
# approve it once by hand. packaging/Read Me First.txt (copied onto the disk image) says
# how in a build that is not notarised, and leaves it out of one that is: its lines between
# "#adhoc-begin" and "#adhoc-end" are only in the first, those between "#notarised-begin"
# and "#notarised-end" only in the second, and the marker lines in neither.
#
# LICENSE and THIRD-PARTY-LICENSES.txt go into Contents/Resources and onto the disk image.
# The second is made from about.toml and about.hbs by cargo-about and records the sha256 of
# the Cargo.lock it was made from; the script refuses to bundle when Cargo.lock is another.
#
# The whiteboard's editor (Excalidraw, built into crates/innerword-board-web/dist, which is
# committed) goes into Contents/Resources/Whiteboard, one copy for both executables; its
# licenses (dist/NOTICES.txt) are there and on the disk image as
# THIRD-PARTY-LICENSES-WHITEBOARD.txt. Where node is, dist/ must be what web/ builds (node
# build.mjs --check). Both executables are built with INNER_WORD_BUNDLED=1, so that they
# hold no path of this machine and look for the whiteboard's files only in their bundle.
#
# The books' reader (pdf.js and foliate-js, built into crates/innerword-book-web/dist, which
# is committed) goes into Contents/Resources/Reader the same way: checked against what its
# web/ builds where node is, its licenses there and on the disk image as
# THIRD-PARTY-LICENSES-READER.txt.
#
# The script is non-interactive and stops at the first failing step.

set -euo pipefail

APP_NAME="Inner Word"
BIN_NAME="inner-word"
CRATE="innerword-app"
TOOL_NAME="innerword"
TOOL_CRATE="innerword-cli"
BUNDLE_ID="app.innerword.InnerWord"
SMOKE_TIMEOUT_SECS=60

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PACKAGING="$ROOT/packaging"
DIST="${INNER_WORD_DIST_DIR:-$ROOT/dist}"
PLIST_SRC="$PACKAGING/Info.plist"
ICNS="$PACKAGING/InnerWord.icns"
README="$PACKAGING/Read Me First.txt"
LICENSE_FILE="$ROOT/LICENSE"
NOTICES="$ROOT/THIRD-PARTY-LICENSES.txt"
NOTICES_COMMAND="scripts/bundle.sh --third-party-licenses"
PLISTBUDDY=/usr/libexec/PlistBuddy
# The whiteboard's editor: its built folder, and where it goes in the bundle.
BOARD_WEB="$ROOT/crates/innerword-board-web"
BOARD_DIST="$BOARD_WEB/dist"
BOARD_FOLDER="Whiteboard"
BOARD_NOTICES_ON_IMAGE="THIRD-PARTY-LICENSES-WHITEBOARD.txt"
# The books' reader, likewise.
READER_WEB="$ROOT/crates/innerword-book-web"
READER_DIST="$READER_WEB/dist"
READER_FOLDER="Reader"
READER_NOTICES_ON_IMAGE="THIRD-PARTY-LICENSES-READER.txt"
# Signing and notarising (see the top of this file).
DEVELOPER_ID="Developer ID Application: BasalBit GmbH (679U5BD77D)"
TEAM_ID="679U5BD77D"
NOTARY_PROFILE="${INNER_WORD_NOTARY_PROFILE:-innerword-notary}"
NOTARY_KEYCHAIN="${INNER_WORD_NOTARY_KEYCHAIN:-}"
NOTARY_TIMEOUT="${INNER_WORD_NOTARY_TIMEOUT:-45m}"

UNIVERSAL=0
SMOKE=1
NOTICES_ONLY=0
SIGN_WANTED=auto     # auto | developer-id | adhoc
NOTARIZE_WANTED=1
for arg in "$@"; do
    case "$arg" in
        --universal) UNIVERSAL=1 ;;
        --no-smoke-test) SMOKE=0 ;;
        --developer-id) SIGN_WANTED=developer-id ;;
        --adhoc) SIGN_WANTED=adhoc ;;
        --no-notarize) NOTARIZE_WANTED=0 ;;
        --third-party-licenses) NOTICES_ONLY=1 ;;
        -h|--help) awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}"; exit 0 ;;
        *) echo "bundle: unknown argument: $arg (try --help)" >&2; exit 2 ;;
    esac
done

step() { printf '\n==> %s\n' "$*"; }
die() { echo "bundle: error: $*" >&2; exit 1; }

[[ "$(uname -s)" == "Darwin" ]] || die "this script only runs on macOS"
for tool in cargo codesign hdiutil lipo vtool shasum xattr ditto plutil "$PLISTBUDDY"; do
    command -v "$tool" >/dev/null || die "required tool not found: $tool"
done

# How this build is signed: SIGN_MODE is developer-id or adhoc, NOTARIZE 1 or 0.
has_developer_id() { security find-identity -v -p codesigning 2>/dev/null | grep -qF "\"$DEVELOPER_ID\""; }
case "$SIGN_WANTED" in
    adhoc) SIGN_MODE=adhoc ;;
    developer-id)
        has_developer_id || die "--developer-id: the keychain has no valid \"$DEVELOPER_ID\" (security find-identity -v -p codesigning)"
        SIGN_MODE=developer-id ;;
    auto) if has_developer_id; then SIGN_MODE=developer-id; else SIGN_MODE=adhoc; fi ;;
esac
NOTARIZE=0
if [[ "$SIGN_MODE" == developer-id && $NOTARIZE_WANTED -eq 1 ]]; then
    NOTARIZE=1
    xcrun --find notarytool >/dev/null 2>&1 || die "xcrun notarytool not found (Xcode or its command line tools)"
    xcrun --find stapler >/dev/null 2>&1 || die "xcrun stapler not found (Xcode or its command line tools)"
fi
case "$SIGN_MODE/$NOTARIZE" in
    developer-id/1) SIGNING_SAYS="signed with the Developer ID of team $TEAM_ID and notarised by Apple" ;;
    developer-id/0) SIGNING_SAYS="signed with the Developer ID of team $TEAM_ID, NOT notarised (--no-notarize)" ;;
    *) SIGNING_SAYS="signed ad hoc, NOT notarised (no Developer ID in the keychain, or --adhoc): recipients approve it by hand" ;;
esac
[[ $NOTICES_ONLY -eq 1 ]] || echo "bundle: this build is $SIGNING_SAYS"
for f in "$PLIST_SRC" "$ICNS" "$README" "$LICENSE_FILE"; do
    [[ -f "$f" ]] || die "missing $f (the icon is generated by scripts/make-icon.sh)"
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/inner-word-bundle.XXXXXX")"
MOUNT_POINT=""
APP_PID=""
cleanup() {
    local status=$?
    if [[ -n "$APP_PID" ]] && kill -0 "$APP_PID" 2>/dev/null; then kill -9 "$APP_PID" 2>/dev/null || true; fi
    if [[ -n "$MOUNT_POINT" && -d "$MOUNT_POINT/$APP_NAME.app" ]]; then
        hdiutil detach "$MOUNT_POINT" -force -quiet || true
    fi
    rm -rf "$WORK"
    if [[ $status -ne 0 ]]; then echo "bundle: FAILED (exit $status)" >&2; fi
}
trap cleanup EXIT

cd "$ROOT"

# ---------------------------------------------------------------- third-party licenses
# The notices of every crate compiled into the app or the tool. `--workspace` is the union
# of the two: every crate of the workspace is linked into one of them, and our own crates
# (publish = false) are left out by about.toml. Build and dev dependencies and other
# platforms are left out too.
lock_sha256() { shasum -a 256 "$ROOT/Cargo.lock" | awk '{print $1}'; }

make_notices() {
    command -v cargo-about >/dev/null \
        || die "cargo-about is not installed: cargo binstall cargo-about (or cargo install cargo-about --locked)"
    local body="$WORK/notices-body.txt" json="$WORK/notices.json" out="$WORK/notices.txt"
    local manifest dir extra mpl
    step "Making THIRD-PARTY-LICENSES.txt with cargo-about"
    cargo about generate --locked --fail --workspace about.hbs -o "$body"
    cargo about generate --locked --fail --workspace --format json -o "$json"
    # about.hbs names two things by hand: option-ext 0.2.0 as the one crate under MPL-2.0,
    # with where its source is (MPL-2.0, section 3.2), and SQLite, compiled in by
    # libsqlite3-sys. When that is no longer so, those paragraphs have to change first.
    mpl="$(grep -o '"count":[0-9]*,"name":"Mozilla Public License 2.0"' "$json" | sed -E 's/"count":([0-9]*),.*/\1/' || true)"
    [[ "$mpl" == 1 ]] && grep -q '"manifest_path":"[^"]*/option-ext-0\.2\.0/Cargo\.toml"' "$json" \
        || die "the crates under MPL-2.0 are no longer just option-ext 0.2.0: change its paragraph in about.hbs, then run $NOTICES_COMMAND again"
    grep -q '"manifest_path":"[^"]*/libsqlite3-sys-[^"/]*/Cargo\.toml"' "$json" \
        || die "libsqlite3-sys is no longer among the crates: change the paragraph on SQLite in about.hbs, then run $NOTICES_COMMAND again"
    {
        printf 'Third-party licenses of Inner Word\n'
        printf 'Generated from Cargo.lock sha256 %s\n' "$(lock_sha256)"
        printf 'by: %s (cargo about generate --locked --fail --workspace about.hbs, with about.toml)\n' "$NOTICES_COMMAND"
        printf 'Do not edit by hand. scripts/bundle.sh refuses to bundle once Cargo.lock has changed.\n\n'
        cat "$body"
        # Texts a crate ships beside its license that go with it: rav1e's PATENTS (the
        # Alliance for Open Media Patent License 1.0), NOTICE files, the AUTHORS file a
        # license names as its copyright holders.
        grep -o '"manifest_path": *"[^"]*"' "$json" | sed -E 's/.*"([^"]*)"$/\1/' | sort -u \
            | while IFS= read -r manifest; do
                dir="$(dirname "$manifest")"
                for extra in PATENTS NOTICE NOTICE.txt NOTICE.md AUTHORS; do
                    [[ -f "$dir/$extra" ]] || continue
                    printf '================================================================================\n'
                    printf '%s of %s\n' "$extra" "$(basename "$dir")"
                    printf '================================================================================\n\n'
                    # (rav1e's PATENTS is Windows-1252, the rest UTF-8.)
                    if iconv -f UTF-8 -t UTF-8 "$dir/$extra" >/dev/null 2>&1; then
                        cat "$dir/$extra"
                    else
                        iconv -f WINDOWS-1252 -t UTF-8 "$dir/$extra"
                    fi
                    printf '\n'
                done
            done
    } | LC_ALL=C tr -d '\r' >"$out"
    iconv -f UTF-8 -t UTF-8 "$out" >/dev/null || die "the notices are not UTF-8 text"
    mv "$out" "$NOTICES"
    echo "written: $NOTICES ($(wc -l <"$NOTICES" | tr -d ' ') lines)"
}

# check_notices: THIRD-PARTY-LICENSES.txt is there and was made from this Cargo.lock.
check_notices() {
    local recorded current
    [[ -f "$NOTICES" ]] || die "missing $NOTICES; make it with: $NOTICES_COMMAND"
    recorded="$(LC_ALL=C sed -n -E 's/^Generated from Cargo\.lock sha256 ([0-9a-f]{64})$/\1/p' "$NOTICES" | head -1)"
    current="$(lock_sha256)"
    [[ -n "$recorded" ]] || die "$NOTICES does not say which Cargo.lock it was made from; make it again with: $NOTICES_COMMAND"
    [[ "$recorded" == "$current" ]] \
        || die "THIRD-PARTY-LICENSES.txt was made from another Cargo.lock (sha256 $recorded, now $current); make it again with: $NOTICES_COMMAND, and commit it"
    echo "third-party licenses: made from this Cargo.lock ($current)"
}

if [[ $NOTICES_ONLY -eq 1 ]]; then
    make_notices
    check_notices
    exit 0
fi
check_notices

# ---------------------------------------------------------------- the whiteboard's bundle
# check_board_folder <folder> <where>: the four files the app and the tool read first are
# there, and every file MANIFEST.json lists (and no other, but the manifest itself).
check_board_folder() {
    local folder="$1" where="$2" f listed present
    for f in index.html export.html MANIFEST.json NOTICES.txt; do
        [[ -f "$folder/$f" ]] || die "$f of the whiteboard's editor is missing from $where"
    done
    listed="$(grep -o '"path": *"[^"]*"' "$folder/MANIFEST.json" | wc -l | tr -d ' ')"
    present="$(cd "$folder" && find . -type f ! -name MANIFEST.json | wc -l | tr -d ' ')"
    [[ "$listed" -gt 0 && "$listed" == "$present" ]] \
        || die "the whiteboard's editor in $where has $present files, its MANIFEST.json lists $listed"
}
check_board_folder "$BOARD_DIST" "crates/innerword-board-web/dist"
if command -v node >/dev/null; then
    if [[ -d "$BOARD_WEB/web/node_modules" ]]; then
        step "Checking that the whiteboard's dist/ is what its sources build"
        (cd "$BOARD_WEB/web" && node build.mjs --check) \
            || die "crates/innerword-board-web/dist is not what web/ builds: run node build.mjs there (web/UPGRADING.md) and commit dist/"
    else
        echo "the whiteboard's build check was skipped: its packages are not installed (cd crates/innerword-board-web/web && npm ci --ignore-scripts --no-audit --no-fund)"
    fi
else
    echo "the whiteboard's build check was skipped: node is not on the PATH"
fi
echo "whiteboard's editor: $(grep -o '"path": *"[^"]*"' "$BOARD_DIST/MANIFEST.json" | wc -l | tr -d ' ') files, $(du -sh "$BOARD_DIST" | awk '{print $1}')"

# ---------------------------------------------------------------- the books' reader
# check_reader_folder <folder> <where>: the files the app reads first are there, and every
# file MANIFEST.json lists (and no other, but the manifest itself).
check_reader_folder() {
    local folder="$1" where="$2" f listed present
    for f in index.html boot.js main.js main.css MANIFEST.json NOTICES.txt; do
        [[ -f "$folder/$f" ]] || die "$f of the books' reader is missing from $where"
    done
    listed="$(grep -o '"path": *"[^"]*"' "$folder/MANIFEST.json" | wc -l | tr -d ' ')"
    present="$(cd "$folder" && find . -type f ! -name MANIFEST.json | wc -l | tr -d ' ')"
    [[ "$listed" -gt 0 && "$listed" == "$present" ]] \
        || die "the books' reader in $where has $present files, its MANIFEST.json lists $listed"
}
check_reader_folder "$READER_DIST" "crates/innerword-book-web/dist"
if command -v node >/dev/null && [[ -d "$READER_WEB/web/node_modules" ]]; then
    step "Checking that the reader's dist/ is what its sources build"
    (cd "$READER_WEB/web" && node build.mjs --check) \
        || die "crates/innerword-book-web/dist is not what web/ builds: run node build.mjs there (web/UPGRADING.md) and commit dist/"
else
    echo "the reader's build check was skipped: node or its packages are not installed (cd crates/innerword-book-web/web && npm ci --ignore-scripts --no-audit --no-fund)"
fi
echo "books' reader: $(grep -o '"path": *"[^"]*"' "$READER_DIST/MANIFEST.json" | wc -l | tr -d ' ') files, $(du -sh "$READER_DIST" | awk '{print $1}')"

# ---------------------------------------------------------------- version and targets
VERSION="$(cargo pkgid -p "$CRATE" | sed -E 's/.*[#@]//')"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+ ]] || die "could not read the version of $CRATE (got '$VERSION')"

MIN_MACOS="$("$PLISTBUDDY" -c 'Print :LSMinimumSystemVersion' "$PLIST_SRC")"
[[ -n "$MIN_MACOS" ]] || die "LSMinimumSystemVersion missing from $PLIST_SRC"
export MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS"

HOST_TARGET="$(rustc -vV | sed -n 's/^host: //p')"
case "$HOST_TARGET" in
    aarch64-apple-darwin) NATIVE_ARCH=arm64 ;;
    x86_64-apple-darwin) NATIVE_ARCH=x86_64 ;;
    *) die "unsupported host target: $HOST_TARGET" ;;
esac
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

if [[ $UNIVERSAL -eq 1 ]]; then ARCH_LABEL=universal; else ARCH_LABEL="$NATIVE_ARCH"; fi
APP="$DIST/$APP_NAME.app"
DMG="$DIST/Inner-Word-$VERSION-$ARCH_LABEL.dmg"

echo "Inner Word $VERSION, $ARCH_LABEL, minimum macOS $MIN_MACOS"

# ---------------------------------------------------------------- build
# Both executables, each for every architecture asked for. INNER_WORD_BUNDLED: they compile
# no path of this machine in, and find the whiteboard's editor only in their bundle.
export INNER_WORD_BUNDLED=1
BINARY="$WORK/$BIN_NAME"
TOOL="$WORK/$TOOL_NAME"
if [[ $UNIVERSAL -eq 1 ]]; then
    SLICES=()
    TOOL_SLICES=()
    for target in aarch64-apple-darwin x86_64-apple-darwin; do
        step "Building release binaries for $target"
        cargo build --release -p "$CRATE" --bin "$BIN_NAME" --target "$target"
        cargo build --release -p "$TOOL_CRATE" --bin "$TOOL_NAME" --target "$target"
        SLICES+=("$TARGET_DIR/$target/release/$BIN_NAME")
        TOOL_SLICES+=("$TARGET_DIR/$target/release/$TOOL_NAME")
    done
    step "Joining the two architectures with lipo"
    lipo -create "${SLICES[@]}" -output "$BINARY"
    lipo -create "${TOOL_SLICES[@]}" -output "$TOOL"
else
    step "Building release binaries for $HOST_TARGET"
    cargo build --release -p "$CRATE" --bin "$BIN_NAME"
    cargo build --release -p "$TOOL_CRATE" --bin "$TOOL_NAME"
    cp "$TARGET_DIR/release/$BIN_NAME" "$BINARY"
    cp "$TARGET_DIR/release/$TOOL_NAME" "$TOOL"
fi

# The deployment target the linker recorded in each slice must not be newer than what
# Info.plist promises. (arm64 is always at least 11.0: no older macOS runs on it.)
# (Command output is captured before it is filtered: with pipefail, a filter that stops
# reading early would turn into a SIGPIPE failure of the command in front of it.)
version_le() {
    local sorted
    sorted="$(printf '%s\n%s\n' "$1" "$2" | sort -t. -k1,1n -k2,2n -k3,3n)"
    [[ "${sorted%%$'\n'*}" == "$1" ]]
}
# check_binary <file> <name>: the architectures and the minimum macOS of each slice.
check_binary() {
    local file="$1" name="$2" archs arch build_info minos allowed
    archs="$(lipo -archs "$file")"
    echo "$name: architectures: $archs"
    if [[ $UNIVERSAL -eq 1 ]]; then
        [[ "$archs" == *arm64* && "$archs" == *x86_64* ]] || die "the universal $name is missing a slice: $archs"
    else
        [[ "$archs" == "$NATIVE_ARCH" ]] || die "expected a $NATIVE_ARCH $name, got: $archs"
    fi
    for arch in $archs; do
        build_info="$(vtool -arch "$arch" -show-build "$file")"
        minos="$(awk '($1 == "minos" || $1 == "version") && !seen { print $2; seen = 1 }' <<<"$build_info")"
        [[ -n "$minos" ]] || die "could not read the minimum OS version of the $arch slice of $name"
        allowed="$MIN_MACOS"
        if [[ "$arch" == arm64 ]] && version_le "$MIN_MACOS" 11.0; then allowed=11.0; fi
        echo "$name: minimum macOS recorded in the $arch slice: $minos"
        version_le "$minos" "$allowed" || die "the $arch slice of $name needs macOS $minos, but Info.plist promises $MIN_MACOS"
    done
}
check_binary "$BINARY" "$BIN_NAME"
check_binary "$TOOL" "$TOOL_NAME"

# ---------------------------------------------------------------- assemble the .app
step "Assembling $APP_NAME.app"
STAGE_APP="$WORK/$APP_NAME.app"
mkdir -p "$STAGE_APP/Contents/MacOS" "$STAGE_APP/Contents/Resources"
cp "$BINARY" "$STAGE_APP/Contents/MacOS/$BIN_NAME"
cp "$TOOL" "$STAGE_APP/Contents/MacOS/$TOOL_NAME"
chmod 755 "$STAGE_APP/Contents/MacOS/$BIN_NAME" "$STAGE_APP/Contents/MacOS/$TOOL_NAME"
cp "$ICNS" "$STAGE_APP/Contents/Resources/InnerWord.icns"
cp "$LICENSE_FILE" "$STAGE_APP/Contents/Resources/LICENSE"
cp "$NOTICES" "$STAGE_APP/Contents/Resources/THIRD-PARTY-LICENSES.txt"
# The whiteboard's editor, once for both executables (sealed by the bundle's signature).
ditto "$BOARD_DIST" "$STAGE_APP/Contents/Resources/$BOARD_FOLDER"
diff -rq "$BOARD_DIST" "$STAGE_APP/Contents/Resources/$BOARD_FOLDER" >/dev/null \
    || die "the whiteboard's editor was not copied whole into the app"
check_board_folder "$STAGE_APP/Contents/Resources/$BOARD_FOLDER" "the app"
# The books' reader.
ditto "$READER_DIST" "$STAGE_APP/Contents/Resources/$READER_FOLDER"
diff -rq "$READER_DIST" "$STAGE_APP/Contents/Resources/$READER_FOLDER" >/dev/null \
    || die "the books' reader was not copied whole into the app"
check_reader_folder "$STAGE_APP/Contents/Resources/$READER_FOLDER" "the app"
cp "$PLIST_SRC" "$STAGE_APP/Contents/Info.plist"
printf 'APPL????' > "$STAGE_APP/Contents/PkgInfo"
"$PLISTBUDDY" -c "Set :CFBundleShortVersionString $VERSION" "$STAGE_APP/Contents/Info.plist"
"$PLISTBUDDY" -c "Set :CFBundleVersion $VERSION" "$STAGE_APP/Contents/Info.plist"
# Updates (docs/auto-update-design.md, 3.3 and 5.3): the feed of this flavour, and the
# key its signature is checked with, which packaging/Info.plist carries once the release
# owner made it (9.1). Without the key the build has no feed, and so no updater.
UPDATE_KEY="$("$PLISTBUDDY" -c 'Print :SUPublicEDKey' "$PLIST_SRC" 2>/dev/null || true)"
if [[ -n "$UPDATE_KEY" ]]; then
    [[ "$UPDATE_KEY" =~ ^[A-Za-z0-9+/]{43}=$ ]] \
        || die "SUPublicEDKey in $PLIST_SRC is not an Ed25519 public key in base64"
    FEED_URL="https://innerword.io/updates/macos-$ARCH_LABEL.xml"
    "$PLISTBUDDY" -c "Add :SUFeedURL string $FEED_URL" "$STAGE_APP/Contents/Info.plist"
    echo "Updates: $FEED_URL"
else
    echo "Updates: none in this build (packaging/Info.plist has no SUPublicEDKey yet)"
fi
plutil -lint "$STAGE_APP/Contents/Info.plist" >/dev/null
[[ "$("$PLISTBUDDY" -c 'Print :CFBundleIdentifier' "$STAGE_APP/Contents/Info.plist")" == "$BUNDLE_ID" ]] \
    || die "Info.plist does not carry the bundle id $BUNDLE_ID"
[[ "$("$PLISTBUDDY" -c 'Print :CFBundleExecutable' "$STAGE_APP/Contents/Info.plist")" == "$BIN_NAME" ]] \
    || die "Info.plist does not name the executable $BIN_NAME"
# Extended attributes (Finder info, resource forks) make codesign refuse the bundle.
xattr -cr "$STAGE_APP"

# ---------------------------------------------------------------- sign
if [[ "$SIGN_MODE" == developer-id ]]; then
    step "Signing with $DEVELOPER_ID (hardened runtime, secure timestamp)"
    # The hardened runtime is what notarisation asks for. The app needs none of the
    # exceptions it can be given (no JIT of its own, no foreign libraries loaded, no
    # DYLD_ variables): WebKit runs pages and whiteboards in processes of its own.
    SIGN_ARGS=(--sign "$DEVELOPER_ID" --options runtime --timestamp)
else
    step "Signing (ad hoc)"
    SIGN_ARGS=(--sign - --timestamp=none)
fi
# Inside out: the tool is code nested in the bundle and has to carry its own signature
# before the bundle is sealed over it.
codesign --force "${SIGN_ARGS[@]}" --identifier "$BUNDLE_ID.$TOOL_NAME" "$STAGE_APP/Contents/MacOS/$TOOL_NAME"
codesign --force "${SIGN_ARGS[@]}" --identifier "$BUNDLE_ID" "$STAGE_APP"
codesign --verify --deep --strict --verbose=2 "$STAGE_APP"
codesign --verify --strict --verbose=2 "$STAGE_APP/Contents/MacOS/$TOOL_NAME"
# check_signature <what> <code> <identifier>: the signature is the one this build means.
check_signature() {
    local what="$1" code="$2" identifier="$3" info
    info="$(codesign --display --verbose=2 "$code" 2>&1)"
    grep -E '^(Identifier|Format|Signature|Authority|TeamIdentifier|Timestamp|CodeDirectory)' <<<"$info" | sed 's/^/    /' || true
    grep -q "^Identifier=$identifier\$" <<<"$info" || die "$what does not carry the identifier $identifier"
    if [[ "$SIGN_MODE" == developer-id ]]; then
        grep -qF "Authority=$DEVELOPER_ID" <<<"$info" || die "$what is not signed with $DEVELOPER_ID"
        grep -q "^TeamIdentifier=$TEAM_ID\$" <<<"$info" || die "$what does not name the team $TEAM_ID"
        grep -q '^Timestamp=' <<<"$info" || die "$what has no secure timestamp"
        grep -q '^CodeDirectory.*(runtime)' <<<"$info" || die "$what is not signed with the hardened runtime"
    else
        grep -q '^Signature=adhoc$' <<<"$info" || die "$what is not ad-hoc signed"
    fi
}
check_signature "the bundle" "$STAGE_APP" "$BUNDLE_ID"
check_signature "the $TOOL_NAME tool in the bundle" "$STAGE_APP/Contents/MacOS/$TOOL_NAME" "$BUNDLE_ID.$TOOL_NAME"

mkdir -p "$DIST"
rm -rf "$APP"
ditto "$STAGE_APP" "$APP"
codesign --verify --deep --strict "$APP"
codesign --verify --strict "$APP/Contents/MacOS/$TOOL_NAME"
echo "app: $APP"
echo "tool: $APP/Contents/MacOS/$TOOL_NAME"

# ---------------------------------------------------------------- smoke test
# wait_for_app <log>: waits until the app started in the background ($APP_PID) has ended,
# and fails when it does not within the time limit or ends with an error.
wait_for_app() {
    local log="$1" waited=0 status=0
    while kill -0 "$APP_PID" 2>/dev/null; do
        if [[ $waited -ge $((SMOKE_TIMEOUT_SECS * 2)) ]]; then
            kill -9 "$APP_PID" 2>/dev/null || true
            sed 's/^/    /' "$log" >&2
            die "the app did not quit within ${SMOKE_TIMEOUT_SECS}s"
        fi
        sleep 0.5
        waited=$((waited + 1))
    done
    wait "$APP_PID" || status=$?
    APP_PID=""
    sed 's/^/    /' "$log"
    [[ $status -eq 0 ]] || die "the app exited with status $status"
}

if [[ $SMOKE -eq 1 ]]; then
    step "Smoke test: launching the bundled binary against a temporary library"
    SMOKE_DATA="$WORK/smoke-data"
    SMOKE_LOG="$WORK/smoke.log"
    INNER_WORD_DATA_DIR="$SMOKE_DATA" INNER_WORD_AUTOMATION="wait:1500; info; quit" \
        "$APP/Contents/MacOS/$BIN_NAME" >"$SMOKE_LOG" 2>&1 &
    APP_PID=$!
    wait_for_app "$SMOKE_LOG"
    [[ -d "$SMOKE_DATA" ]] || die "the app did not create its data directory ($SMOKE_DATA)"
    echo "smoke test passed: launched, ran the automation script, quit with status 0"

    # The tool, as an agent runs it: by its path in the bundle, on a library of its own.
    # (Never the real one: every call names the temporary directory, and the variable is
    # set too, so that a call that lost its option still could not reach it.)
    step "Smoke test: the bundled $TOOL_NAME tool against a temporary library"
    BUNDLED_TOOL="$APP/Contents/MacOS/$TOOL_NAME"
    TOOL_DATA="$WORK/tool-data"
    TOOL_OUT="$WORK/tool.out"
    TOOL_LOG="$WORK/tool-app.log"
    export INNER_WORD_DATA_DIR="$TOOL_DATA"
    # run_tool <expected exit code> <arguments>: output and errors go to $TOOL_OUT.
    run_tool() {
        local expected="$1" status=0
        shift
        "$BUNDLED_TOOL" --library "$TOOL_DATA" "$@" >"$TOOL_OUT" 2>&1 || status=$?
        if [[ $status -ne $expected ]]; then
            sed 's/^/    /' "$TOOL_OUT" >&2
            die "$TOOL_NAME $* exited with status $status, expected $expected"
        fi
    }
    tool_said() {
        grep -q -- "$1" "$TOOL_OUT" || { sed 's/^/    /' "$TOOL_OUT" >&2; die "the output of the tool does not have: $1"; }
    }

    run_tool 0 --version
    tool_said "^$TOOL_NAME $VERSION\$"
    echo "version: $(cat "$TOOL_OUT")"

    # With the app closed the tool does everything: create a document, read it back.
    run_tool 0 create "Tool smoke test" --content $'# Tool smoke test\n\nWritten by the bundled tool.'
    sed 's/^/    /' "$TOOL_OUT"
    run_tool 0 get "Tool smoke test"
    tool_said "Written by the bundled tool."
    echo "created a document and read it back"

    # With the app open on that library: the app shows what the tool wrote, reading still
    # works, and a change the tool makes is carried out by the app: it arrives in the
    # window and in the library; a page the tool adds (its check in WebKit, in a child of the
    # bundled tool) is stored by the app. The script of the app waits for three changes by agents,
    # prints what it shows, switches "Agents can make changes while Inner Word is open"
    # off and waits to be told to quit.
    INNER_WORD_AUTOMATION="wait:1500; keys:cmd-p; type:Tool smoke; keys:enter; wait:300; state; agents:3:180000; wait:300; state; keys:cmd-p; type:Tool smoke; keys:enter; wait:300; dump; agents:off; state; log:the switch is off; wait:120000; quit" \
        "$APP/Contents/MacOS/$BIN_NAME" >"$TOOL_LOG" 2>&1 &
    APP_PID=$!
    # wait_for_log <text> <what>: until the app's log has the text.
    wait_for_log() {
        local waited=0
        until grep -q -- "$1" "$TOOL_LOG" 2>/dev/null; do
            kill -0 "$APP_PID" 2>/dev/null || { sed 's/^/    /' "$TOOL_LOG" >&2; die "the app ended before $2"; }
            [[ $waited -lt $((SMOKE_TIMEOUT_SECS * 2)) ]] || { sed 's/^/    /' "$TOOL_LOG" >&2; die "the app did not get to where $2 within ${SMOKE_TIMEOUT_SECS}s"; }
            sleep 0.5
            waited=$((waited + 1))
        done
    }
    wait_for_log 'document=' "it showed the library"
    grep -q 'title="Tool smoke test"' "$TOOL_LOG" \
        || { sed 's/^/    /' "$TOOL_LOG" >&2; die "the app does not show the document the tool created"; }
    grep -q 'live=\[channel=open switch=on' "$TOOL_LOG" \
        || { sed 's/^/    /' "$TOOL_LOG" >&2; die "the app did not open its channel for agents"; }
    echo "the app shows the document the tool created, and its channel for agents is open"
    run_tool 0 get "Tool smoke test"
    tool_said "Written by the bundled tool."
    echo "read while the app is open"
    run_tool 0 status
    sed 's/^/    /' "$TOOL_OUT"
    # Two changes while the app is open: to the document it shows, and a new document.
    run_tool 0 append "Tool smoke test" --content "Added while the app was open." --author Smoke
    sed 's/^/    /' "$TOOL_OUT"
    run_tool 0 create "Written while open" --content "Stored through the app." --author Smoke
    sed 's/^/    /' "$TOOL_OUT"
    # A tiny page, offline already: the tool checks it in WebKit and the app stores it.
    SMOKE_PAGE="$WORK/smoke-page"
    mkdir -p "$SMOKE_PAGE"
    printf '%s\n' '<!doctype html><html><head><meta charset="utf-8"><title>Smoke Page</title></head>' \
        '<body><h1>Smoke Page</h1><p>Kept whole by the bundled tool.</p></body></html>' >"$SMOKE_PAGE/index.html"
    run_tool 0 page add "$SMOKE_PAGE" --author Smoke
    sed 's/^/    /' "$TOOL_OUT"
    tool_said "added page:"
    wait_for_log 'the switch is off' "the changes of the tool had arrived"
    # The page is the last change. A change that arrives while the note of the one before
    # is still up joins it ("Smoke made 3 changes in the library"), which depends on how
    # long the check of the page took; either note is right.
    grep -qE 'changes=3 last="Smoke (added “Smoke Page”|made [23] changes in the library)"' "$TOOL_LOG" \
        || { sed 's/^/    /' "$TOOL_LOG" >&2; die "the app did not count three changes by the tool, the page last"; }
    grep -q 'text: .*Added while the app was open\.' "$TOOL_LOG" \
        || { sed 's/^/    /' "$TOOL_LOG" >&2; die "the text the tool appended is not in the window of the app"; }
    echo "the app made the three changes and shows the appended text"
    run_tool 0 list
    tool_said "Written while open"
    run_tool 0 get "Tool smoke test"
    tool_said "Added while the app was open."
    run_tool 0 get "Written while open"
    tool_said "Stored through the app."
    run_tool 0 pages
    tool_said "Smoke Page"
    run_tool 0 get "Smoke Page"
    tool_said "Kept whole by the bundled tool."
    echo "the three changes are in the library, the page with its text"
    # With the owner's switch off the old rule holds: a change is refused with the exit
    # code for "the app is open" (5), says why, and changes nothing. Reading goes on.
    grep -q 'live=\[channel=open switch=off' "$TOOL_LOG" \
        || { sed 's/^/    /' "$TOOL_LOG" >&2; die "the switch for changes by agents is not off"; }
    run_tool 5 create "Refused while open" --content "This must not be stored."
    sed 's/^/    /' "$TOOL_OUT"
    tool_said "switched off"
    run_tool 5 append "Tool smoke test" --content "This must not be stored."
    run_tool 5 page add "$SMOKE_PAGE" --title "Refused page" --author Smoke
    run_tool 0 list
    if grep -q "Refused page" "$TOOL_OUT"; then die "a page was added with the switch off"; fi
    if grep -q "Refused while open" "$TOOL_OUT"; then die "a document was created with the switch off"; fi
    run_tool 0 get "Tool smoke test"
    if grep -q "This must not be stored." "$TOOL_OUT"; then die "a document was changed with the switch off"; fi
    tool_said "Added while the app was open."
    echo "with the switch off changes were refused (exit code 5), and nothing was changed"
    # The MCP server of the tool, which the assistant's side chat starts for its read-only
    # tools, reads the library while the app has it open.
    MCP_OUT="$WORK/mcp.out"
    printf '%s\n' \
        '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"0"}}}' \
        '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
        '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_library","arguments":{}}}' \
        | "$BUNDLED_TOOL" --library "$TOOL_DATA" mcp >"$MCP_OUT" 2>&1 \
        || { sed 's/^/    /' "$MCP_OUT" >&2; die "the MCP server of the tool failed while the app was open"; }
    grep -q '"id":2' "$MCP_OUT" && grep -q 'Tool smoke test' "$MCP_OUT" \
        || { sed 's/^/    /' "$MCP_OUT" >&2; die "the MCP server did not list the library while the app was open"; }
    echo "the MCP server lists the library while the app is open"

    # The app is asked to quit the way "kill" asks: it saves and ends with status 0.
    kill -TERM "$APP_PID"
    wait_for_app "$TOOL_LOG"
    # And with the app closed again, the tool writes again.
    run_tool 0 append "Tool smoke test" --content "Added after the app was closed."
    run_tool 0 get "Tool smoke test"
    tool_said "Added after the app was closed."
    tool_said "Added while the app was open."
    echo "smoke test passed: the tool writes with the app closed, through the app while it is open, and only reads with the switch off"

    # The assistant, on the fake engine (which starts no program and spends nothing; the
    # real one is never used by this script): it is shown, the side chat takes a message
    # about the open document and gets its answer, and the tools it would be given are the
    # MCP server of the tool in this very bundle, on this library.
    step "Smoke test: the assistant in the bundled app, on the fake engine"
    ASSISTANT_LOG="$WORK/assistant-app.log"
    INNER_WORD_ASSISTANT_FAKE=ready \
    INNER_WORD_AUTOMATION="wait:1500; keys:cmd-p; type:Tool smoke; keys:enter; wait:300; keys:cmd-3; wait:300; type:Is this a test?; keys:enter; wait:600; state; quit" \
        "$APP/Contents/MacOS/$BIN_NAME" >"$ASSISTANT_LOG" 2>&1 &
    APP_PID=$!
    wait_for_app "$ASSISTANT_LOG"
    assistant_said() {
        grep -qF -- "$1" "$ASSISTANT_LOG" || die "the state of the app does not have: $1"
    }
    assistant_said 'assistant=[shown=true'
    assistant_said 'side=[document="Tool smoke test" messages=2 answering=false last=done'
    # The executable's path with its symbolic links resolved, as the app names the tool.
    RESOLVED_TOOL="$(cd "$APP/Contents/MacOS" && pwd -P)/$TOOL_NAME"
    RESOLVED_DATA="$(cd "$TOOL_DATA" && pwd -P)"
    grep -qF -- "tools=[$RESOLVED_TOOL --library $RESOLVED_DATA mcp]" "$ASSISTANT_LOG" \
        || grep -qF -- "tools=[$RESOLVED_TOOL --library $TOOL_DATA mcp]" "$ASSISTANT_LOG" \
        || die "the side chat's tools are not the MCP server of the bundled tool on this library"
    echo "smoke test passed: the assistant answers in the side chat, with the bundled tool as its tools"

    # The keyboard shortcuts: a key recorded in the list of the bundled app is in force,
    # is stored with the library, and is there at the next launch.
    step "Smoke test: a keyboard shortcut changed in the bundled app"
    KEYS_LOG="$WORK/keys-app.log"
    INNER_WORD_AUTOMATION="wait:1500; keys:cmd-/; wait:300; type:bold; wait:200; keys:enter; keys:cmd-alt-b; keys:enter; wait:300; state; quit" \
        "$APP/Contents/MacOS/$BIN_NAME" >"$KEYS_LOG" 2>&1 &
    APP_PID=$!
    wait_for_app "$KEYS_LOG"
    grep -qF -- 'selected="Bold" keys=[cmd-alt-b] default=[cmd-b] (changed)' "$KEYS_LOG" \
        || die "the list of keyboard shortcuts did not give Bold the key that was pressed"
    INNER_WORD_AUTOMATION="wait:1500; state; quit" \
        "$APP/Contents/MacOS/$BIN_NAME" >"$KEYS_LOG" 2>&1 &
    APP_PID=$!
    wait_for_app "$KEYS_LOG"
    grep -qF -- 'keys=[changed=1]' "$KEYS_LOG" \
        || die "the changed keyboard shortcut was not there at the next launch"
    echo "smoke test passed: a key changed in the list is stored with the library and kept"

    # A whiteboard, while the bundled app is open: the bundled tool makes one and draws on
    # it (the app carries both out), reads it back and exports it as a PDF, which a child
    # of the bundled tool makes in WebKit from the editor in Contents/Resources/Whiteboard.
    step "Smoke test: a whiteboard through the bundled tool, the app open"
    BOARD_LOG="$WORK/board-app.log"
    # (The switch was turned off by the first run on this library: on again.)
    INNER_WORD_AUTOMATION="wait:1500; agents:on; log:ready for a whiteboard; agents:2:180000; wait:300; state; quit" \
        "$APP/Contents/MacOS/$BIN_NAME" >"$BOARD_LOG" 2>&1 &
    APP_PID=$!
    TOOL_LOG_SAVED="$TOOL_LOG"
    TOOL_LOG="$BOARD_LOG"
    wait_for_log 'ready for a whiteboard' "it was ready for a whiteboard"
    run_tool 0 board new "Smoke Board" --author Smoke
    sed 's/^/    /' "$TOOL_OUT"
    tool_said "made board:"
    SMOKE_BOARD="$(sed -n -E 's/.*made (board:[0-9]+).*/\1/p' "$TOOL_OUT" | head -1)"
    [[ -n "$SMOKE_BOARD" ]] || die "the tool did not say which whiteboard it made"
    run_tool 0 board add "$SMOKE_BOARD" --author Smoke \
        --content '[{"type":"rectangle","id":"box","x":0,"y":0,"width":260,"height":110,"label":{"text":"Smoke label"}}]'
    sed 's/^/    /' "$TOOL_OUT"
    tool_said "added to $SMOKE_BOARD"
    run_tool 0 get "$SMOKE_BOARD"
    tool_said 'label "Smoke label"'
    SMOKE_PDF="$WORK/smoke-board.pdf"
    run_tool 0 export "$SMOKE_BOARD" "$SMOKE_PDF"
    sed 's/^/    /' "$TOOL_OUT"
    # The PDF read back with PDFKit: one page, whose text has the label.
    PDF_SAYS="$(osascript -l JavaScript -e 'function run(argv) { ObjC.import("PDFKit"); const d = $.PDFDocument.alloc.initWithURL($.NSURL.fileURLWithPath(argv[0])); if (!d || d.isNil()) return "unreadable"; return d.pageCount + " page(s): " + d.string.js; }' "$SMOKE_PDF")"
    echo "    the PDF: ${PDF_SAYS//$'\n'/ }"
    [[ "$PDF_SAYS" == "1 page(s): "*"Smoke label"* ]] \
        || die "the whiteboard's PDF is not one page with the label ($PDF_SAYS)"
    wait_for_app "$BOARD_LOG"
    grep -q 'live=\[channel=open switch=on waiting=0 changes=2' "$BOARD_LOG" \
        || die "the app did not carry out the two changes to the whiteboard"
    TOOL_LOG="$TOOL_LOG_SAVED"
    echo "smoke test passed: a whiteboard made, drawn on, read and exported as a PDF by the bundled tool"

    # A book: the bundled app adds one and shows it with the reader in
    # Contents/Resources/Reader, and the bundled tool lists it and writes its file back.
    step "Smoke test: a book in the bundled app"
    BOOK_LOG="$WORK/book-app.log"
    SMOKE_BOOK="$WORK/smoke-book.fb2"
    cat >"$SMOKE_BOOK" <<'FB2'
<?xml version="1.0" encoding="utf-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"><description><title-info>
<author><first-name>Smoke</first-name><last-name>Author</last-name></author>
<book-title>Smoke Book</book-title><lang>en</lang></title-info></description>
<body><section><title><p>One</p></title><p>A page of the smoke test.</p></section></body></FictionBook>
FB2
    INNER_WORD_AUTOMATION="wait:1500; book:import:$SMOKE_BOOK; book:wait; state; quit" \
        "$APP/Contents/MacOS/$BIN_NAME" >"$BOOK_LOG" 2>&1 &
    APP_PID=$!
    wait_for_app "$BOOK_LOG"
    grep -qE 'book=\[id=[0-9]+ kind=fb2 state=loaded' "$BOOK_LOG" \
        || die "the bundled app did not show the book in its reader"
    run_tool 0 books
    sed 's/^/    /' "$TOOL_OUT"
    tool_said "Smoke Author  FB2"
    SMOKE_BOOK_ID="$(sed -n -E 's/^(book:[0-9]+) .*Smoke Book.*/\1/p' "$TOOL_OUT" | head -1)"
    run_tool 0 export "$SMOKE_BOOK_ID" "$WORK/smoke-book-again.fb2"
    cmp -s "$SMOKE_BOOK" "$WORK/smoke-book-again.fb2" \
        || die "the book was not exported as the file it came as"
    unset INNER_WORD_DATA_DIR
    echo "smoke test passed: a book added and shown by the bundled app, listed and exported by the bundled tool"
else
    step "Smoke test skipped (--no-smoke-test)"
fi

# ---------------------------------------------------------------- notarisation
# notarize <file> <what>: sends a zip or a disk image to Apple's notary service and waits for
# its verdict; anything but "Accepted" fails the build with Apple's log of the submission.
notarize() {
    local file="$1" what="$2" out id status code=0 auth
    auth=(--keychain-profile "$NOTARY_PROFILE")
    if [[ -n "$NOTARY_KEYCHAIN" ]]; then auth+=(--keychain "$NOTARY_KEYCHAIN"); fi
    echo "sending $what to Apple's notary service (profile $NOTARY_PROFILE; this takes minutes, waiting up to $NOTARY_TIMEOUT)"
    # notarytool writes its answer to stdout when Apple has answered and to stderr when it
    # gave up waiting, so both are read, and the two fields are found by pattern.
    out="$(xcrun notarytool submit "$file" "${auth[@]}" --wait --timeout "$NOTARY_TIMEOUT" --output-format json 2>&1)" || code=$?
    echo "$out" | sed 's/^/    /'
    id="$(sed -nE 's/.*"id" *: *"([0-9A-Fa-f-]{36})".*/\1/p' <<<"$out" | head -n 1)"
    status="$(sed -nE 's/.*"status" *: *"([^"]*)".*/\1/p' <<<"$out" | head -n 1)"
    if [[ -z "$id" ]]; then
        die "notarytool could not submit $what (exit $code; is the keychain profile $NOTARY_PROFILE there, and the Mac's screen unlocked (the profile cannot be read while it is locked)? xcrun notarytool store-credentials $NOTARY_PROFILE --apple-id <Apple ID> --team-id $TEAM_ID, in a terminal of its own)"
    fi
    if [[ -z "$status" ]]; then
        die "Apple had not finished checking $what (submission $id) after $NOTARY_TIMEOUT; nothing was found wrong. A team's first submissions can take hours, later ones minutes. When 'xcrun notarytool info $id --keychain-profile $NOTARY_PROFILE' says Accepted, run this script again (INNER_WORD_NOTARY_TIMEOUT sets the wait)"
    fi
    echo "    submission $id: $status"
    if [[ "$status" != Accepted ]]; then
        xcrun notarytool log "$id" "${auth[@]}" >&2 || true
        die "Apple did not accept $what (status: $status); its log is above"
    fi
}
# check_notarised <item> <execute|open> <what>: the ticket is stapled and Gatekeeper takes it.
check_notarised() {
    local item="$1" type="$2" what="$3" verdict
    xcrun stapler validate -q "$item" || die "the ticket stapled to $what does not validate"
    if [[ "$type" == open ]]; then
        verdict="$(spctl --assess --type open --context context:primary-signature --verbose=4 "$item" 2>&1)" \
            || { echo "$verdict" >&2; die "Gatekeeper refuses $what"; }
    else
        verdict="$(spctl --assess --type "$type" --verbose=4 "$item" 2>&1)" \
            || { echo "$verdict" >&2; die "Gatekeeper refuses $what"; }
    fi
    echo "$verdict" | sed 's/^/    /'
    grep -q 'source=Notarized Developer ID' <<<"$verdict" || die "Gatekeeper does not see $what as notarised"
}
if [[ $NOTARIZE -eq 1 ]]; then
    step "Notarising the app"
    # The app gets a ticket of its own, so that it opens without a warning wherever it is
    # copied, also offline; the disk image gets one below.
    ditto -c -k --keepParent "$APP" "$WORK/notarize-app.zip"
    notarize "$WORK/notarize-app.zip" "the app"
    xcrun stapler staple -q "$APP" || die "the ticket could not be stapled to the app"
    codesign --verify --deep --strict "$APP" || die "the app fails signature verification after stapling"
    check_notarised "$APP" execute "the app"
fi

# ---------------------------------------------------------------- disk image
step "Building the disk image"
DMG_STAGE="$WORK/dmg"
mkdir -p "$DMG_STAGE"
ditto "$APP" "$DMG_STAGE/$APP_NAME.app"
ln -s /Applications "$DMG_STAGE/Applications"
# The read-me as this build needs it: the steps to approve the first launch only where
# macOS will block it (see the top of this file).
if [[ $NOTARIZE -eq 1 ]]; then README_KEEPS=notarised; else README_KEEPS=adhoc; fi
for section in adhoc notarised; do
    [[ "$(grep -c "^#$section-begin\$" "$README")" == "$(grep -c "^#$section-end\$" "$README")" ]] \
        || die "Read Me First.txt: the #$section-begin and #$section-end lines do not pair up"
done
awk -v keep="$README_KEEPS" '
    /^#(adhoc|notarised)-begin$/ { section = substr($0, 2, index($0, "-") - 2); next }
    /^#(adhoc|notarised)-end$/ { section = ""; next }
    section == "" || section == keep { print }
' "$README" > "$DMG_STAGE/Read Me First.txt"
! grep -qE '^#(adhoc|notarised)-(begin|end)$' "$DMG_STAGE/Read Me First.txt" \
    || die "a marker line was left in Read Me First.txt"
cp "$LICENSE_FILE" "$DMG_STAGE/LICENSE"
cp "$NOTICES" "$DMG_STAGE/THIRD-PARTY-LICENSES.txt"
cp "$BOARD_DIST/NOTICES.txt" "$DMG_STAGE/$BOARD_NOTICES_ON_IMAGE"
cp "$READER_DIST/NOTICES.txt" "$DMG_STAGE/$READER_NOTICES_ON_IMAGE"
rm -f "$DMG"
# ULMO (lzma) needs macOS 10.15 to mount, which is also the app's minimum.
hdiutil create -volname "$APP_NAME" -srcfolder "$DMG_STAGE" -fs HFS+ -format ULMO -ov -quiet "$DMG"
if [[ "$SIGN_MODE" == developer-id ]]; then
    codesign --force --sign "$DEVELOPER_ID" --timestamp --identifier "$BUNDLE_ID.dmg" "$DMG"
    codesign --verify --strict "$DMG" || die "the disk image fails signature verification"
fi
hdiutil verify -quiet "$DMG"

step "Checking the disk image"
MOUNT_POINT="$WORK/mount"
mkdir -p "$MOUNT_POINT"
hdiutil attach "$DMG" -readonly -nobrowse -noautoopen -noverify -mountpoint "$MOUNT_POINT" -quiet
ls -la "$MOUNT_POINT" | sed 's/^/    /'
[[ -x "$MOUNT_POINT/$APP_NAME.app/Contents/MacOS/$BIN_NAME" ]] || die "the app is missing from the disk image"
[[ -x "$MOUNT_POINT/$APP_NAME.app/Contents/MacOS/$TOOL_NAME" ]] || die "the $TOOL_NAME tool is missing from the app in the disk image"
[[ -f "$MOUNT_POINT/Read Me First.txt" ]] || die "Read Me First.txt is missing from the disk image"
for f in LICENSE THIRD-PARTY-LICENSES.txt; do
    [[ -f "$MOUNT_POINT/$f" ]] || die "$f is missing from the disk image"
    [[ -f "$MOUNT_POINT/$APP_NAME.app/Contents/Resources/$f" ]] || die "$f is missing from Contents/Resources of the app in the disk image"
done
[[ -f "$MOUNT_POINT/$BOARD_NOTICES_ON_IMAGE" ]] || die "$BOARD_NOTICES_ON_IMAGE is missing from the disk image"
cmp -s "$MOUNT_POINT/$BOARD_NOTICES_ON_IMAGE" "$MOUNT_POINT/$APP_NAME.app/Contents/Resources/$BOARD_FOLDER/NOTICES.txt" \
    || die "$BOARD_NOTICES_ON_IMAGE on the disk image is not the NOTICES.txt of the whiteboard's editor in the app"
check_board_folder "$MOUNT_POINT/$APP_NAME.app/Contents/Resources/$BOARD_FOLDER" "the app on the disk image"
[[ -f "$MOUNT_POINT/$READER_NOTICES_ON_IMAGE" ]] || die "$READER_NOTICES_ON_IMAGE is missing from the disk image"
cmp -s "$MOUNT_POINT/$READER_NOTICES_ON_IMAGE" "$MOUNT_POINT/$APP_NAME.app/Contents/Resources/$READER_FOLDER/NOTICES.txt" \
    || die "$READER_NOTICES_ON_IMAGE on the disk image is not the NOTICES.txt of the books' reader in the app"
check_reader_folder "$MOUNT_POINT/$APP_NAME.app/Contents/Resources/$READER_FOLDER" "the app on the disk image"
[[ "$(readlink "$MOUNT_POINT/Applications")" == "/Applications" ]] || die "the Applications link is missing from the disk image"
codesign --verify --deep --strict "$MOUNT_POINT/$APP_NAME.app" || die "the app inside the disk image fails signature verification"
codesign --verify --strict "$MOUNT_POINT/$APP_NAME.app/Contents/MacOS/$TOOL_NAME" || die "the $TOOL_NAME tool inside the disk image fails signature verification"
# The tool runs from the image as it stands (it only prints its version: no library is opened).
IMAGE_TOOL_VERSION="$("$MOUNT_POINT/$APP_NAME.app/Contents/MacOS/$TOOL_NAME" --version)"
[[ "$IMAGE_TOOL_VERSION" == "$TOOL_NAME $VERSION" ]] || die "the $TOOL_NAME tool inside the disk image says '$IMAGE_TOOL_VERSION', expected '$TOOL_NAME $VERSION'"
if [[ $NOTARIZE -eq 1 ]]; then
    xcrun stapler validate -q "$MOUNT_POINT/$APP_NAME.app" || die "the app inside the disk image carries no valid ticket"
    ! grep -q 'Open Anyway' "$MOUNT_POINT/Read Me First.txt" || die "the read-me of a notarised build still tells how to approve the first launch"
else
    grep -q 'Open Anyway' "$MOUNT_POINT/Read Me First.txt" || die "the read-me of a build that is not notarised does not tell how to approve the first launch"
fi
hdiutil detach "$MOUNT_POINT" -quiet || hdiutil detach "$MOUNT_POINT" -force -quiet
MOUNT_POINT=""
echo "disk image contents and signature verified"

if [[ $NOTARIZE -eq 1 ]]; then
    step "Notarising the disk image"
    notarize "$DMG" "the disk image"
    xcrun stapler staple -q "$DMG" || die "the ticket could not be stapled to the disk image"
    check_notarised "$DMG" open "the disk image"
fi

# ---------------------------------------------------------------- summary
step "Done"
echo "app:     $APP ($(du -sh "$APP" | awk '{print $1}'))"
echo "tool:    $APP/Contents/MacOS/$TOOL_NAME ($(du -h "$APP/Contents/MacOS/$TOOL_NAME" | awk '{print $1}'))"
echo "editor:  $APP/Contents/Resources/$BOARD_FOLDER ($(du -sh "$APP/Contents/Resources/$BOARD_FOLDER" | awk '{print $1}'))"
echo "reader:  $APP/Contents/Resources/$READER_FOLDER ($(du -sh "$APP/Contents/Resources/$READER_FOLDER" | awk '{print $1}'))"
echo "dmg:     $DMG"
echo "size:    $(stat -f %z "$DMG") bytes ($(du -h "$DMG" | awk '{print $1}'))"
echo "sha256:  $(shasum -a 256 "$DMG" | awk '{print $1}')"
echo "signing: $SIGNING_SAYS"
