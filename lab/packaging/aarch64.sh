#!/usr/bin/env bash
# The aarch64 tarball and Flatpak, built and run on Erebus without an ARM machine: a Fedora 44 VM (ARM_VM, default
# ind-vox-arm-1) with podman and qemu-user's binfmt, where an arm64 container builds as the release workflow's job on
# GitHub's ubuntu-24.04-arm runner did before 2.0.0's builds (the same fedora:44 image and packages, the same scripts). Emulated, so slow
# (a build from nothing takes about an hour, one where only Vox Nubis's crates changed half an hour); the build is
# kept in the VM, so the next one builds only what changed. No release carries aarch64 since then (ROADMAP.md, "On ARM"); this builds one where a need shows.
#
#   lab/packaging/aarch64.sh tarball OUT_DIR     the tarball of this checkout's files (committed or not) into
#                                                OUT_DIR/vox-nubis-aarch64.tar.gz, numbered as ci/version.sh numbers
#                                                the tree (VOX_NUBIS_VERSION overrides)
#   lab/packaging/aarch64.sh flatpak OUT_DIR     the Flatpak of HEAD into OUT_DIR/vox-nubis-aarch64.flatpak
#                                                (linux/packaging/flatpak/build.sh, its container arm64)
#   lab/packaging/aarch64.sh run DISTRO TARBALL  install-test.sh on the tarball, with this checkout's README.md, in
#                                                an arm64 container of DISTRO (fedora:44, ubuntu:26.04; Arch's
#                                                image is x86_64 alone)
#   lab/packaging/aarch64.sh shell               a shell in the VM
#
# The VM is warm (lab/warm.sh): it keeps its podman images and cargo's state, with a user.expires WARM_HOURS ahead
# (default 72), renewed on each use. lab/packaging/aarch64.sh down deletes it.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
EREBUS_DIR=${EREBUS_DIR:-$(cd "$repo/.." && pwd)/erebus}
[ -f "$EREBUS_DIR/lib/erebus.sh" ] || { echo "no lib/erebus.sh in EREBUS_DIR=$EREBUS_DIR" >&2; exit 1; }
. "$EREBUS_DIR/lib/erebus.sh"
P=lab
VM=${ARM_VM:-ind-vox-arm-1}
. "$here/../warm.sh"
vm() { inc exec --project "$P" "$VM" -- "$@" </dev/null; }

# The packages the release workflow's linux job installed for the tarball before 2.0.0's builds, gh and appstream
# aside: this builds the tarball alone.
packages="git gcc gcc-c++ cmake cargo rust gtk4-devel libadwaita-devel libvpx-devel nasm gstreamer1-devel
  gstreamer1-plugins-base-devel python3 binutils tar gzip findutils meson ninja-build clang which"
# Tagged by its packages, so a changed list builds a new image rather than reuse one without them.
builder=localhost/vox-nubis-aarch64-builder:$(echo $packages | sha256sum | cut -c1-12)

up() {
  if [ -z "$(state "$P" "$VM")" ]; then
    step "launching $VM (fedora/44/cloud VM, 8 vCPU, 12 GiB, 80 GiB)"
    inc launch images:fedora/44/cloud "$VM" --vm --project "$P" -c user.expires="$(expires_at)" \
      -c limits.cpu=8 -c limits.memory=12GiB -d root,size=80GiB </dev/null
    wait_cloud_init "$P" "$VM"
    # qemu-user for arm64, which systemd-binfmt registers with the F flag, so containers run it too.
    vm sh -c 'dnf -y -q install podman qemu-user-static-aarch64 >/var/log/aarch64-dnf.log 2>&1 &&
      systemctl restart systemd-binfmt' || die "dnf install failed (/var/log/aarch64-dnf.log in $VM)"
  else
    [ "$(state "$P" "$VM")" = RUNNING ] || inc start --project "$P" "$VM" </dev/null
    renew "$VM"
    wait_for "$P" "$VM" "the VM agent" true
  fi
  vm test -e /proc/sys/fs/binfmt_misc/qemu-aarch64 || die "$VM has no qemu-aarch64 binfmt"
}

# This checkout's files, committed or not, as the tree to build, with what ci/version.sh says of it.
push_tree() {
  local version
  version=${VOX_NUBIS_VERSION:-$(cd "$repo" && ci/version.sh)}
  vm sh -c 'rm -rf /root/src && mkdir -p /root/src /root/out /root/cache/registry /root/cache/target'
  (cd "$repo" && git ls-files -z --cached --others --exclude-standard | xargs -0 tar -cf - --no-recursion) |
    inc exec --project "$P" "$VM" -- tar -xf - -C /root/src
  echo "$version"
}

tarball() {
  local out=${1:?usage: lab/packaging/aarch64.sh tarball OUT_DIR} version
  up
  mkdir -p "$out"
  version=$(push_tree)
  if ! vm podman image exists "$builder"; then
    step "the builder's image, once: fedora:44 for arm64 with the workflow's packages"
    vm sh -c "printf 'FROM registry.fedoraproject.org/fedora:44\nRUN dnf install -y -q $(echo $packages) && dnf clean all\n' |
      podman build -q --arch arm64 -t $builder -f - /root/out" >/dev/null
  fi
  step "building Vox Nubis $version for aarch64 (emulated: slow)"
  vm podman run --rm --arch arm64 --security-opt label=disable -v /root/src:/src -v /root/out:/out \
    -v /root/cache/registry:/root/.cargo/registry -v /root/cache/target:/target -e VOX_NUBIS_TARGET_ROOT=/target \
    -e VOX_NUBIS_VERSION="$version" -e CARGO_BUILD_JOBS=8 -w /src "$builder" \
    bash -c 'uname -m && linux/packaging/vox-nubis-tarball.sh /out'
  inc file pull --project "$P" "$VM/root/out/vox-nubis-aarch64.tar.gz" "$out/" </dev/null
  step "-> $out/vox-nubis-aarch64.tar.gz"
}

flatpak() {
  local out=${1:?usage: lab/packaging/aarch64.sh flatpak OUT_DIR}
  up
  mkdir -p "$out"
  (cd "$repo" && git archive --format=tar HEAD) | inc exec --project "$P" "$VM" -- sh -c \
    'rm -rf /root/flatpak-src && mkdir -p /root/flatpak-src && tar -xf - -C /root/flatpak-src &&
     cd /root/flatpak-src && git init -q && git add -A && git -c user.name=lab -c user.email=lab@vox.invalid commit -qm tree'
  vm sh -c 'command -v git >/dev/null || dnf -y -q install git'
  step "building the Flatpak of HEAD for aarch64 (emulated: slow)"
  vm sh -c "cd /root/flatpak-src && VOX_NUBIS_VERSION=$(cd "$repo" && ci/version.sh) VOX_NUBIS_PLATFORM=linux/arm64 \
    VOX_NUBIS_FLATPAK_HOME=/root/cache/flatpak linux/packaging/flatpak/build.sh /root/out"
  inc file pull --project "$P" "$VM/root/out/vox-nubis-aarch64.flatpak" "$out/" </dev/null
  step "-> $out/vox-nubis-aarch64.flatpak"
}

run() {
  local distro=${1:?usage: lab/packaging/aarch64.sh run DISTRO TARBALL} file=${2:?usage: lab/packaging/aarch64.sh run DISTRO TARBALL}
  up
  vm sh -c 'rm -rf /root/run && mkdir -p /root/run/packages'
  inc file push --project "$P" "$file" "$VM/root/run/packages/$(basename "$file")" </dev/null
  inc file push --project "$P" "$repo/README.md" "$VM/root/run/packages/README.md" </dev/null
  inc file push --project "$P" "$here/install-test.sh" "$VM/root/run/install-test.sh" --mode 0755 </dev/null
  step "install-test.sh in $distro for arm64"
  vm podman run --rm --arch arm64 --security-opt label=disable -v /root/run/packages:/root/packages \
    -v /root/run/install-test.sh:/root/install-test.sh:ro "docker.io/library/$distro" /root/install-test.sh
}

case ${1:-} in
  tarball) shift; tarball "$@" ;;
  flatpak) shift; flatpak "$@" ;;
  run) shift; run "$@" ;;
  shell) up; inc exec --project "$P" "$VM" -- bash ;;
  down) inc delete --project "$P" -f "$VM" </dev/null ;;
  *) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$0"; exit 2 ;;
esac
