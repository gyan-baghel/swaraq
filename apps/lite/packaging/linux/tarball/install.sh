#!/bin/sh
# Install Vanuku Dictate from this folder. No root needed: the default is your own ~/.local.
#
#   ./install.sh                  into ~/.local          (binary, app-menu entry, icon)
#   ./install.sh --system         into /usr/local        (run it as root, or with sudo)
#   ./install.sh --prefix /opt/x  into any folder
#
# Afterwards run `vanuku-dictate setup` once. Remove everything with ./uninstall.sh.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
prefix="${HOME:?HOME is not set}/.local"
app_id=com.vanuku.Dictate

while [ $# -gt 0 ]; do
    case "$1" in
        --system) prefix=/usr/local ;;
        --prefix)
            [ $# -ge 2 ] || { echo "install.sh: --prefix needs a folder" >&2; exit 2; }
            prefix=$2
            shift
            ;;
        --prefix=*) prefix=${1#--prefix=} ;;
        -h | --help)
            sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *) echo "install.sh: unknown option $1 (try --help)" >&2; exit 2 ;;
    esac
    shift
done

case "$prefix" in /*) ;; *) echo "install.sh: the prefix must be an absolute path" >&2; exit 2 ;; esac
[ -x "$here/bin/vanuku-dictate" ] || { echo "install.sh: $here/bin/vanuku-dictate is missing; run this from the unpacked folder" >&2; exit 1; }

# The one thing the program needs that we cannot ship: the sound library.
if command -v ldconfig >/dev/null 2>&1 && ! ldconfig -p 2>/dev/null | grep -q 'libasound\.so\.2'; then
    echo "note: libasound.so.2 was not found. Install your distribution's ALSA library" >&2
    echo "      (Debian/Ubuntu: libasound2, Fedora: alsa-lib) or the program will not start." >&2
fi

bin="$prefix/bin"
apps="$prefix/share/applications"
icons="$prefix/share/icons/hicolor/scalable/apps"
meta="$prefix/share/metainfo"
doc="$prefix/share/doc/vanuku-dictate"
mkdir -p "$bin" "$apps" "$icons" "$meta" "$doc"

install -m 755 "$here/bin/vanuku-dictate" "$bin/vanuku-dictate"
install -m 644 "$here/share/icons/hicolor/scalable/apps/$app_id.svg" "$icons/$app_id.svg"
install -m 644 "$here/share/metainfo/$app_id.metainfo.xml" "$meta/$app_id.metainfo.xml"
for f in "$here"/share/doc/vanuku-dictate/*; do
    install -m 644 "$f" "$doc/"
done

# The entry must name the binary by its full path: ~/.local/bin is not always on the menu's PATH.
# Characters special inside a quoted Exec value (and in sed's replacement) are escaped.
exec_path=$(printf '%s' "$bin/vanuku-dictate" | sed -e 's/[\\"`$]/\\\\&/g' -e 's/[&|]/\\&/g')
sed "s|^Exec=vanuku-dictate |Exec=\"$exec_path\" |" \
    "$here/share/applications/$app_id.desktop" > "$apps/$app_id.desktop"
chmod 644 "$apps/$app_id.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database "$apps" 2>/dev/null || true; fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" 2>/dev/null || true; fi

echo "Installed Vanuku Dictate to $prefix"
case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "note: $bin is not on your PATH. Add it, or run $bin/vanuku-dictate directly." ;;
esac
echo "Next: run  $bin/vanuku-dictate setup"
