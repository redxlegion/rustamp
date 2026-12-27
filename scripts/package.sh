#!/usr/bin/env bash
# Assembles the installable rustamp artifacts for the platform it runs on:
# a macOS .app bundle and .dmg, a Windows zip, or a Linux tarball, each
# containing the release binary and the packaging documents.
#
# Usage: scripts/package.sh [--out-dir DIR]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The physical working directory, used to resolve a relative --out-dir.
cwd="$(pwd -P)"

platform="$(uname -s)"
arch="$(uname -m)"

# The release ships one archive per platform. The architecture of the
# platform this script runs on comes from uname -m; the other two are the
# architectures the release targets.
macos_arch="arm64"
windows_arch="x86_64"
linux_arch="x86_64"
case "$platform" in
    Darwin) macos_arch="$arch" ;;
    Linux) linux_arch="$arch" ;;
    MINGW*|CYGWIN*|MSYS*) windows_arch="$arch" ;;
esac

require_tool() {
    local tool
    for tool in "$@"; do
        command -v "$tool" >/dev/null 2>&1 || {
            echo "package.sh: required tool not found: $tool" >&2
            exit 1
        }
    done
}

usage() {
    cat <<EOF
Usage: scripts/package.sh [--out-dir DIR]

Builds the release binary and the icon, then writes the artifact for the
platform it runs on into DIR:

  rustamp-<version>-macos-$macos_arch.dmg
  rustamp-<version>-windows-$windows_arch.zip
  rustamp-<version>-linux-$linux_arch.tar.gz

DIR defaults to the repository's dist/ directory; a relative DIR is
resolved against the current directory.

On macOS it also writes Rustamp.app into DIR.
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

# The output directory is resolved against the invoking directory, before the
# script moves into the repository root, so a relative --out-dir keeps
# pointing at the place the caller asked for.
case "$out_dir" in
    /*|[A-Za-z]:/*|[A-Za-z]:\\*) ;;
    *) out_dir="$cwd/$out_dir" ;;
esac
if [ "${#out_dir}" -gt 1 ]; then
    out_dir="${out_dir%/}"
fi

# Everything below runs from the repository root, so the cargo commands find
# the workspace no matter where the script was invoked from.
cd "$root"

# The tools are checked before the release build, so a missing one does not
# waste a full build first.
require_tool cargo
case "$platform" in
    Darwin)
        require_tool iconutil hdiutil codesign plutil
        ;;
    Linux)
        require_tool tar
        ;;
    MINGW*|CYGWIN*|MSYS*)
        require_tool zip
        ;;
    *)
        echo "package.sh: unsupported platform: $platform" >&2
        exit 1
        ;;
esac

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

version="$(awk '
    /^\[workspace\.package\]/ { in_workspace_package = 1; next }
    /^\[/ { in_workspace_package = 0 }
    in_workspace_package && /^[[:space:]]*version[[:space:]]*=/ {
        if (match($0, /"[^"]*"/)) {
            print substr($0, RSTART + 1, RLENGTH - 2)
            exit
        }
    }
' "$root/Cargo.toml")"
[ -n "$version" ] || {
    echo "package.sh: could not read the workspace version from $root/Cargo.toml" >&2
    exit 1
}

mkdir -p "$out_dir"

cargo build --release --locked

staging="$(mktemp -d)"
icon_dir="$staging/icon"
cargo run -p wa-icon --release --locked -- "$icon_dir"

case "$platform" in
    Darwin)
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
        cp "$root/target/release/rustamp.exe" "$staging/rustamp.exe"
        cp "$root/packaging/README.md" "$root/packaging/NOTICE.md" "$staging/"
        zip_file="$out_dir/rustamp-$version-windows-$arch.zip"
        rm -f "$zip_file"
        (cd "$staging" && zip "$zip_file" rustamp.exe README.md NOTICE.md)
        ;;
esac

rm -rf "$staging"
staging=""
echo "package.sh: wrote artifacts to $out_dir"
