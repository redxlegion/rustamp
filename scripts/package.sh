#!/usr/bin/env bash
# Assembles the installable rustamp artifacts for the platform it runs on:
# a macOS .app bundle and .dmg, a Windows zip, or a Linux tarball, each
# containing the release binary and the packaging documents.
#
# Usage: scripts/package.sh [--out-dir DIR]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
    cat <<'EOF'
Usage: scripts/package.sh [--out-dir DIR]

Builds the release binary and the icon, then writes the artifact for the
platform it runs on into DIR (default: dist/):

  rustamp-<version>-macos-arm64.dmg
  rustamp-<version>-windows-x86_64.zip
  rustamp-<version>-linux-x86_64.tar.gz

On macOS it also writes dist/Rustamp.app.
EOF
}

out_dir="$root/dist"
while [ $# -gt 0 ]; do
    case "$1" in
        --help|-h)
            usage
            exit 0
            ;;
        --out-dir)
            [ $# -ge 2 ] || { echo "package.sh: --out-dir needs an argument" >&2; exit 2; }
            out_dir="$2"
            shift 2
            ;;
        --out-dir=*)
            out_dir="${1#--out-dir=}"
            shift
            ;;
        *)
            echo "package.sh: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

require_tool() {
    command -v "$1" >/dev/null 2>&1 || {
        echo "package.sh: required tool not found: $1" >&2
        exit 1
    }
}

# Staging is removed only on success; on failure it is left in place and its
# path is reported, so a failed step can be inspected instead of hidden.
staging=""
on_exit() {
    local rc=$?
    if [ "$rc" -ne 0 ] && [ -n "$staging" ]; then
        echo "package.sh: failed (exit $rc); staging kept at $staging" >&2
    fi
}
trap on_exit EXIT

version="$(sed -n '/^\[workspace\.package\]/,/^$/p' "$root/Cargo.toml" \
    | sed -n 's/^version = "\(.*\)"/\1/p' | head -n 1)"
[ -n "$version" ] || { echo "package.sh: could not read workspace version from Cargo.toml" >&2; exit 1; }

platform="$(uname -s)"
arch="$(uname -m)"

mkdir -p "$out_dir"

cargo build --release --locked

staging="$(mktemp -d)"
icon_dir="$staging/icon"
cargo run -p wa-icon --release --locked -- "$icon_dir"

case "$platform" in
    Darwin)
        require_tool iconutil
        require_tool hdiutil
        require_tool codesign
        require_tool plutil

        app="$out_dir/Rustamp.app"
        rm -rf "$app"
        mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

        cp "$root/target/release/rustamp" "$app/Contents/MacOS/rustamp"
        chmod +x "$app/Contents/MacOS/rustamp"

        iconutil --convert icns --output "$app/Contents/Resources/AppIcon.icns" "$icon_dir/icon.iconset"

        cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Rustamp</string>
    <key>CFBundleDisplayName</key>
    <string>Rustamp</string>
    <key>CFBundleIdentifier</key>
    <string>dev.rustamp.rustamp</string>
    <key>CFBundleExecutable</key>
    <string>rustamp</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF
        plutil -lint "$app/Contents/Info.plist"

        printf 'APPL????' > "$app/Contents/PkgInfo"

        codesign --sign - "$app"
        codesign --verify --deep --strict "$app"

        dmg_staging="$staging/dmg"
        mkdir -p "$dmg_staging"
        cp -R "$app" "$dmg_staging/Rustamp.app"
        ln -s /Applications "$dmg_staging/Applications"
        cp "$root/packaging/README.md" "$root/packaging/NOTICE.md" "$dmg_staging/"
        cp "$root/packaging/README.md" "$root/packaging/NOTICE.md" "$out_dir/"

        dmg="$out_dir/rustamp-$version-macos-$arch.dmg"
        rm -f "$dmg"
        hdiutil create -volname rustamp -srcfolder "$dmg_staging" -format UDZO "$dmg"
        hdiutil verify "$dmg"
        ;;
    Linux)
        cp "$root/target/release/rustamp" "$staging/rustamp"
        chmod +x "$staging/rustamp"
        cp "$root/packaging/README.md" "$root/packaging/NOTICE.md" "$staging/"
        tarball="$out_dir/rustamp-$version-linux-$arch.tar.gz"
        rm -f "$tarball"
        tar -czf "$tarball" -C "$staging" rustamp README.md NOTICE.md
        ;;
    MINGW*|CYGWIN*|MSYS*)
        require_tool zip
        cp "$root/target/release/rustamp.exe" "$staging/rustamp.exe"
        cp "$root/packaging/README.md" "$root/packaging/NOTICE.md" "$staging/"
        zip_file="$out_dir/rustamp-$version-windows-$arch.zip"
        rm -f "$zip_file"
        (cd "$staging" && zip "$zip_file" rustamp.exe README.md NOTICE.md)
        ;;
    *)
        echo "package.sh: unsupported platform: $platform" >&2
        exit 1
        ;;
esac

rm -rf "$staging"
staging=""
echo "package.sh: wrote artifacts to $out_dir"
