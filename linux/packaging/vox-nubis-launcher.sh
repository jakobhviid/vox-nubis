#!/bin/sh
# Vox Nubis's launcher, `bin/vox-nubis` in the release tarball (ARCHITECTURE.md, "Packaging"). The window,
# libexec/vox-nubis beside it, needs glibc 2.43 and GNOME 49's libraries (libadwaita 1.8, GTK 4.18), and binds every
# symbol as it loads, so on an older system the loader stops it before it can say anything, and someone who opened it
# from the app grid sees nothing. This looks first: an older C library, or a libadwaita older or missing, and it says
# why on stderr and, to someone without a terminal, in a dialog or a notification, and exits with 1. Otherwise it
# becomes the window, with the arguments as given. Adapted from Verso's (THIRD-PARTY-NOTICES.md).

# Where the requirements are, for someone on an older system.
address=https://github.com/jakobhviid/vox-nubis#install

# The install's folder, through links: Homebrew links its bin/vox-nubis to this file in the Caskroom.
here=$(dirname "$(readlink -f "$0" 2>/dev/null || printf '%s\n' "$0")")
window=$(dirname "$here")/libexec/vox-nubis

# This machine's name for its libraries, in the loader's cache (`libc6,x86-64`) and in Debian's folders.
case $(uname -m) in
    aarch64) abi=AArch64 triplet=aarch64-linux-gnu ;;
    *) abi=x86-64 triplet=x86_64-linux-gnu ;;
esac

# The library in the first of the folders on standard input, one a line, that holds it.
holding() {
    while IFS= read -r folder; do
        if [ -n "$folder" ] && [ -f "$folder/libadwaita-1.so.0" ]; then
            printf '%s\n' "$folder/libadwaita-1.so.0"
            return
        fi
    done
}

# The libadwaita the loader takes: the first in LD_LIBRARY_PATH, else the one in the loader's cache (ldconfig, which
# may not be on a user's PATH), else one in the usual folders.
library=$(printf '%s\n' "${LD_LIBRARY_PATH-}" | tr ':' '\n' | holding)
if [ -z "$library" ]; then
    for ldconfig in ldconfig /sbin/ldconfig /usr/sbin/ldconfig; do
        if cache=$("$ldconfig" -p 2>/dev/null); then
            library=$(printf '%s\n' "$cache" | sed -n "s/^[[:space:]]*libadwaita-1\\.so\\.0 (.*$abi.*) => //p" |
                head -n 1)
            break
        fi
    done
fi
if [ -z "$library" ]; then
    library=$(printf '%s\n' /usr/lib64 "/usr/lib/$triplet" /lib64 "/lib/$triplet" /usr/lib /lib | holding)
fi

# The C library's version, as `glibc 2.43`; the window takes a function at its 2.43 version (log10f).
glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc //p')
glibc_new_enough() {
    [ -n "$glibc" ] || return 0
    major=${glibc%%.*}
    minor=${glibc#*.}
    minor=${minor%%.*}
    [ "$major" -gt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -ge 43 ]; }
}

# libadwaita new enough: it has a function 1.8 added, whose name is a string in the library's table of symbols.
if glibc_new_enough && [ -n "$library" ] && LC_ALL=C grep -q adw_shortcuts_dialog_new "$library" 2>/dev/null; then
    # This launcher's path as it was started, links kept (Homebrew's bin/vox-nubis): what a restart for an update
    # starts, which by then is the new version's.
    case $0 in /*) VOX_NUBIS_PROGRAM=$0 && export VOX_NUBIS_PROGRAM ;; esac
    exec "$window" "$@"
fi

needs="Vox Nubis needs glibc 2.43 and GNOME 49's libraries or newer (libadwaita 1.8 and GTK 4.18)"
if ! glibc_new_enough; then
    reason="$needs, and this system's C library is glibc $glibc."
elif [ -n "$library" ]; then
    reason="$needs, and this system's libadwaita is older."
else
    reason="$needs, and this system has no libadwaita."
fi
systems="New enough: Fedora 44 and newer, Ubuntu 26.04 LTS and newer, Arch and other rolling distributions."
flatpak="Vox Nubis's Flatpak runs on older systems: see the address below."
printf 'error: %s\n%s\n%s\nSee %s\n' "$reason" "$systems" "$flatpak" "$address" >&2
if [ -n "$library" ]; then
    printf 'The libadwaita it would load: %s\n' "$library" >&2
fi

# Opened without a terminal (the app grid, a launcher), stderr goes unseen: a dialog where zenity is, which returns 0
# or 1 once closed, else a notification that stays until dismissed.
if [ ! -t 2 ] && [ -n "${WAYLAND_DISPLAY-}${DISPLAY-}" ]; then
    title="Vox Nubis cannot start"
    body=$(printf '%s\n\n%s\n\n%s\n\n%s' "$reason" "$systems" "$flatpak" "$address")
    shown=127
    if command -v zenity >/dev/null 2>&1; then
        zenity --error --title="$title" --width=480 --text="$body" 2>/dev/null
        shown=$?
    fi
    if [ "$shown" -gt 1 ]; then
        notify-send --app-name="Vox Nubis" --icon=dev.hviid.VoxNubis --urgency=critical "$title" "$body" 2>/dev/null ||
            gdbus call --session --dest=org.freedesktop.Notifications --object-path=/org/freedesktop/Notifications \
                --method=org.freedesktop.Notifications.Notify '"Vox Nubis"' 0 '"dev.hviid.VoxNubis"' "\"$title\"" \
                "\"$body\"" '[]' "{'urgency': <byte 2>}" 0 >/dev/null 2>&1
    fi
fi
exit 1
