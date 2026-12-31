#!/bin/sh
# Remove what install.sh put in place (same options: --system, --prefix DIR).
# Your settings and the downloaded language pack (~/.config/vanuku-dictate and
# ~/.local/share/vanuku-dictate) are left alone; delete those folders yourself to remove the ~32 MB model.
set -eu

prefix="${HOME:?HOME is not set}/.local"
app_id=com.vanuku.Dictate

while [ $# -gt 0 ]; do
    case "$1" in
        --system) prefix=/usr/local ;;
        --prefix)
            [ $# -ge 2 ] || { echo "uninstall.sh: --prefix needs a folder" >&2; exit 2; }
            prefix=$2
            shift
            ;;
        --prefix=*) prefix=${1#--prefix=} ;;
        -h | --help) sed -n '2,4p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "uninstall.sh: unknown option $1 (try --help)" >&2; exit 2 ;;
    esac
    shift
done

bin="$prefix/bin/vanuku-dictate"
if [ -x "$bin" ]; then
    # Stop a running daemon and drop the start-at-login entry while there is still a binary to ask.
    "$bin" stop >/dev/null 2>&1 || true
    "$bin" autostart off >/dev/null 2>&1 || true
fi

rm -f "$bin" \
    "$prefix/share/applications/$app_id.desktop" \
    "$prefix/share/icons/hicolor/scalable/apps/$app_id.svg" \
    "$prefix/share/metainfo/$app_id.metainfo.xml"
rm -rf "$prefix/share/doc/vanuku-dictate"
if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database "$prefix/share/applications" 2>/dev/null || true; fi

echo "Removed Vanuku Dictate from $prefix."
echo "Settings and the downloaded language pack are still in ~/.config/vanuku-dictate and ~/.local/share/vanuku-dictate."
