#!/usr/bin/env bash
# mac/dev-app.sh in a Terminal window of the developer's session, where signing reaches the login keychain; its output
# also goes to mac/build/dev-app.log, for a reader over SSH. The window stays open afterwards.
# Terminal passes no arguments: ci/mac.sh leaves them in build/dev-app.args.
cd "$(dirname "$0")" && mkdir -p build
args=$*; if [ -f build/dev-app.args ]; then args=$(cat build/dev-app.args); rm -f build/dev-app.args; fi
zsh -lc "./dev-app.sh $args" 2>&1 | tee build/dev-app.log
echo "exit ${PIPESTATUS[0]}" | tee -a build/dev-app.log
