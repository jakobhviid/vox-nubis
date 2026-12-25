#!/usr/bin/env bash
# mac/release.sh in a Terminal window of the maintainer's session, where signing reaches the login keychain
# (`ci/mac.sh release`, which `ci/release.sh build` runs): the version, the build number and any option come from
# build/release.env, which ci/mac.sh writes first, as a command file opened by Terminal takes no arguments. Its output
# also goes to build/release.log, ending in `exit N`, for a reader over SSH. The window stays open afterwards.
cd "$(dirname "$0")" && mkdir -p build
# shellcheck source=/dev/null
[ -f build/release.env ] && . build/release.env
export VOX_NUBIS_VERSION VOX_NUBIS_BUILD
zsh -lc "./release.sh ${VOX_RELEASE_OPTION:-}" 2>&1 | tee build/release.log
echo "exit ${PIPESTATUS[0]}" | tee -a build/release.log
