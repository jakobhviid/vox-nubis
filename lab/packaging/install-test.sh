#!/bin/sh
# In a throwaway container, as root: install Vox Nubis from /root/packages as a user would, check it, and say how it
# went. The last line is the verdict; the exit code is the result. Adapted from Verso's (THIRD-PARTY-NOTICES.md).
#
#   install-test.sh            the tarball (vox-nubis-VERSION-BUILD-ARCH.tar.gz, or an older release's vox-nubis-ARCH.tar.gz),
#                              with README.md's lines ("The tarball"), run as the
#                              user tester: the launcher hands on to the window (`--version` says the release's version,
#                              or any where /root/packages/VERSION is missing), every library is found, the app grid's
#                              entry runs the install's launcher, both icons are in the icon theme, and the window keeps
#                              running for 10 seconds under a headless Wayland compositor with a session bus. On a system
#                              too old for it (glibc before 2.43), the launcher must say why and exit with 1, without
#                              libadwaita and with the system's.
#   install-test.sh flatpak    the Flatpak, named alike, installed for tester with GNOME's runtime from Flathub: it says
#                              its version and its window keeps running for 10 seconds, as above.
#
# The packages a GNOME desktop already has are installed first: GTK 4, libadwaita and GStreamer's base plugins.
set -u
. /etc/os-release
fail() { echo "FAIL: $*"; exit 1; }
cd /root/packages || fail "no /root/packages"
arch=$(uname -m)
expected=$(cat VERSION 2>/dev/null || true)
mode=${1:-tarball}

if command -v dnf >/dev/null; then
  install_quietly() { dnf -y -q install "$@" >/tmp/packages.log 2>&1; }
  desktop="gtk4 libadwaita gstreamer1-plugins-base weston dbus-daemon"
  old_libadwaita=libadwaita
  # What a container image may lack: useradd, su, awk.
  install_quietly shadow-utils util-linux gawk findutils || fail "could not install the basics"
elif command -v apt-get >/dev/null; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get -qq update >/dev/null 2>&1
  install_quietly() { apt-get -y -qq install "$@" >/tmp/packages.log 2>&1; }
  desktop="libgtk-4-1 libadwaita-1-0 gstreamer1.0-plugins-base weston dbus-daemon dbus-user-session"
  old_libadwaita=libadwaita-1-0
elif command -v pacman >/dev/null; then
  install_quietly() { pacman -Syu --noconfirm --needed "$@" >/tmp/packages.log 2>&1; }
  desktop="gtk4 libadwaita gst-plugins-base weston dbus"
  old_libadwaita=libadwaita
else
  fail "no dnf, apt-get or pacman"
fi
id tester >/dev/null 2>&1 || useradd -m tester || fail "could not add the user tester"
as_tester() { su - tester -c "$1"; }

# The window under a headless weston with a session bus, still running after 10 seconds: its interface and libraries
# loaded. $1 is the command, run as tester.
window_runs() {
  rm -rf /tmp/runtime && mkdir -p /tmp/runtime && chown tester /tmp/runtime && chmod 700 /tmp/runtime
  as_tester "XDG_RUNTIME_DIR=/tmp/runtime weston --backend=headless --socket=wayland-test >/tmp/weston.log 2>&1 &
    weston=\$!
    for attempt in \$(seq 20); do [ -S /tmp/runtime/wayland-test ] && break; sleep 0.5; done
    XDG_RUNTIME_DIR=/tmp/runtime WAYLAND_DISPLAY=wayland-test dbus-run-session -- timeout 10 $1 >/tmp/window.log 2>&1
    status=\$?; kill \$weston; exit \$status"
  [ $? = 124 ] || fail "the window stopped at once: $(tail -1 /tmp/window.log)"
}

if [ "$mode" = flatpak ]; then
  bundle=$(ls vox-nubis-*"$arch".flatpak 2>/dev/null | head -n 1)
  [ -n "$bundle" ] || fail "no Flatpak for $arch in /root/packages"
  install_quietly flatpak weston dbus-daemon dbus-user-session || install_quietly flatpak weston dbus ||
    fail "could not install flatpak: $(tail -2 /tmp/packages.log | tr '\n' ' ')"
  cp "$bundle" /home/tester/ && chown tester "/home/tester/$bundle"
  as_tester "flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo &&
    flatpak install --user -y --noninteractive ./$bundle" >/tmp/install.log 2>&1 ||
    fail "flatpak install: $(tail -2 /tmp/install.log | tr '\n' ' ')"
  version=$(as_tester "flatpak run dev.hviid.VoxNubis --version" 2>/tmp/version.err | awk '{print $3}')
  [ -n "$version" ] || fail "--version said nothing: $(tail -1 /tmp/version.err)"
  [ -z "$expected" ] || [ "$version" = "$expected" ] || fail "--version says $version, the release $expected"
  window_runs "flatpak run dev.hviid.VoxNubis"
  echo "ok: the Flatpak $version installed with $(as_tester 'flatpak list --user --runtime --columns=ref' |
    grep -m 1 org.gnome.Platform/), window started"
  exit 0
fi

tarball=$(ls vox-nubis-*"$arch".tar.gz 2>/dev/null | head -n 1)
[ -n "$tarball" ] || fail "no tarball for $arch in /root/packages"
[ -f README.md ] || fail "no README.md in /root/packages"
# README.md's lines for the tarball: the first sh block after "**The tarball**".
awk '/^\*\*The tarball\*\*/ { found = 1 } found && /^```sh$/ { inside = 1; next } inside && /^```$/ { exit }
  inside { print }' README.md >/tmp/readme-install.sh
[ -s /tmp/readme-install.sh ] || fail "no sh block after **The tarball** in README.md"
sed "s/vox-nubis-[^ ]*x86_64\\.tar\\.gz/$tarball/g" /tmp/readme-install.sh >/home/tester/install.sh
cp "$tarball" /home/tester/ && chown tester "/home/tester/$tarball" /home/tester/install.sh
launcher=/home/tester/.local/opt/vox-nubis/bin/vox-nubis

# Too old: a C library before 2.43, where the window cannot load. The launcher, not the loader, must say why.
case "$ID/${VERSION_ID:-}" in
  ubuntu/24.04 | ubuntu/25.04 | ubuntu/25.10 | debian/13 | fedora/43) too_old=yes ;;
  *) too_old= ;;
esac
if [ -n "$too_old" ]; then
  as_tester "sh -e install.sh" >/tmp/install.log 2>&1 || fail "README.md's lines: $(tail -2 /tmp/install.log | tr '\n' ' ')"
  glibc=$(getconf GNU_LIBC_VERSION | sed 's/^glibc //')
  needs="Vox Nubis needs glibc 2.43 and GNOME 49's libraries or newer (libadwaita 1.8 and GTK 4.18)"
  as_tester "$launcher" >/tmp/launcher.out 2>/tmp/launcher.err
  [ $? = 1 ] || fail "the launcher did not exit with 1 without libadwaita"
  grep -qx "error: $needs, and this system's C library is glibc $glibc." /tmp/launcher.err ||
    fail "the launcher said: $(head -1 /tmp/launcher.err)"
  install_quietly $old_libadwaita || fail "could not install this system's libadwaita"
  as_tester "$launcher" >/tmp/launcher.out 2>/tmp/launcher.err
  [ $? = 1 ] || fail "the launcher did not exit with 1 on this system's libadwaita"
  grep -qx "error: $needs, and this system's C library is glibc $glibc." /tmp/launcher.err ||
    fail "the launcher said: $(head -1 /tmp/launcher.err)"
  found=$(sed -n 's/^The libadwaita it would load: //p' /tmp/launcher.err)
  echo "ok: refused on glibc $glibc, and its launcher says why (${found:-no libadwaita path})"
  exit 0
fi

install_quietly $desktop || fail "could not install GNOME's libraries: $(tail -2 /tmp/packages.log | tr '\n' ' ')"
as_tester "sh -e install.sh" >/tmp/install.log 2>&1 || fail "README.md's lines: $(tail -2 /tmp/install.log | tr '\n' ' ')"
[ -x "$launcher" ] || fail "README.md's lines left no $launcher"

# Through the launcher into the window, which says its version.
version=$(as_tester "$launcher --version" 2>/tmp/version.err | awk '{print $3}')
[ -n "$version" ] || fail "--version said nothing: $(tail -1 /tmp/version.err)"
[ -z "$expected" ] || [ "$version" = "$expected" ] || fail "--version says $version, the release $expected"
missing=$(ldd /home/tester/.local/opt/vox-nubis/libexec/vox-nubis | grep "not found" | awk '{print $1}' | tr '\n' ' ')
[ -z "$missing" ] || fail "the window misses $missing"

# The app grid's entry and the icons, where README.md's lines put them.
entry=/home/tester/.local/share/applications/dev.hviid.VoxNubis.desktop
grep -qx "Exec=$launcher" "$entry" 2>/dev/null || fail "the entry does not run $launcher"
for icon in scalable/apps/dev.hviid.VoxNubis.svg symbolic/apps/dev.hviid.VoxNubis-symbolic.svg; do
  [ -f "/home/tester/.local/share/icons/hicolor/$icon" ] || fail "no $icon in tester's icon theme"
done

window_runs "$launcher"
echo "ok: $version installed with README.md's lines, entry and icons in place, window started"
