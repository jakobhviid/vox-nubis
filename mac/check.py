#!/usr/bin/env python3
"""The Mac app's offline checks, on a Mac after `mac/build-rust.sh`: `python3 mac/check.py`.

Each check is a small program compiled from the app's sources it checks and a file in Tests/, then run. A check of
Swift that calls the core links VoxCore (the bridge's bindings with Vox Nubis's wrapper, in a module of their own, as
the Xcode project builds it) and the bridge's library. One reads the app's sources instead: no intent is made from
an observer (`intents`).
"""
from pathlib import Path
import concurrent.futures
import os
import re
import shutil
import subprocess

repo = Path(__file__).resolve().parent
out = repo / 'build/checks'
out.mkdir(parents=True, exist_ok=True)
os.environ.setdefault('DEVELOPER_DIR', '/Applications/Xcode.app/Contents/Developer')
app = lambda name: f'VoxNubis/App/{name}.swift'
cases = {
    'bridge': ['Tests/BridgeChecks.swift'],
    'account': ['Tests/AccountChecks.swift'],
    'statuses': ['Tests/StatusChecks.swift'],
    'list': ['Tests/ListChecks.swift'],
    'accounts': ['Tests/AccountsChecks.swift'],
    'launch-arguments': [app('LaunchArguments'), 'Tests/LaunchArgumentChecks.swift'],
    'version': [app('AppVersion'), 'Tests/VersionChecks.swift'],
    'timeline': [app('BubbleColors'), app('TextSize'), app('MessageText'), app('Gallery'), 'Tests/TimelineChecks.swift'],
    'composer': [app('BubbleColors'), app('TextSize'), app('ComposerText'), app('OutgoingFiles'), 'Tests/ComposerChecks.swift'],
    'palette': [app('MenuCommands'), 'Tests/PaletteChecks.swift'],
    'playing': [app('FileLoader'), 'Tests/PlayingChecks.swift'],
    'details': ['Tests/DetailsChecks.swift'],
    'sheets': ['Tests/SheetsChecks.swift'],
    'threads-polls': ['Tests/ThreadsPollsChecks.swift'],
    'settings': ['Tests/SettingsChecks.swift'],
    'app-icon': [app('AppIconChoice'), 'Tests/AppIconChecks.swift'],
    'background': ['Tests/BackgroundChecks.swift'],
    'notifications': [app('NotificationContent'), 'Tests/NotificationChecks.swift'],
    'calls': [app('CallAudio'), app('Devices'), app('LaunchArguments'), 'Tests/CallChecks.swift'],
    'video': [app('VideoToolboxCoders'), 'Tests/VideoChecks.swift'],
    'translations': ['Tests/TranslationChecks.swift'],
    'agents': [app('AgentConnection'), 'Tests/AgentChecks.swift'],
    'allowances': ['Tests/AllowanceChecks.swift'],
    'status-for-all': ['Tests/StatusForAllChecks.swift'],
    'unified': ['Tests/UnifiedChecks.swift'],
    'agent-accounts': ['Tests/AgentAccountsChecks.swift'],
    'system': [app('SystemKeys'), 'Tests/SystemChecks.swift'],
    'share': [app('SystemKeys'), 'Shared/ShareFiles.swift', 'Tests/ShareChecks.swift'],
}

# The checks run more than once, each time with these launch arguments; the others run once, with none. The texts in
# Danish and in English, whatever the Mac's own language is.
runs = {'translations': [['-AppleLanguages', '(da)'], ['-AppleLanguages', '(en)']], 'version': [['-AppleLanguages', '(en)']]}

# The checks that link the shared core.
with_core = {'version', 'bridge', 'account', 'accounts', 'statuses', 'list', 'timeline', 'composer', 'palette', 'playing', 'details', 'sheets', 'threads-polls', 'settings', 'app-icon', 'background', 'notifications', 'calls', 'video', 'translations', 'agents', 'allowances', 'status-for-all', 'unified', 'agent-accounts'}
bridge = repo / 'build'
core = out / 'core'
# VoxCore loaded whole: an object file only a conformance needs (BridgeError's LocalizedError) is otherwise left out.
linking_core = ['-I', str(core), '-I', str(bridge / 'headers'), '-Xlinker', '-force_load', '-Xlinker', str(core / 'libVoxCore.a'),
                str(bridge / 'VoxBridge.xcframework/macos-arm64/libvox_bridge.a'), '-framework', 'Security', '-framework', 'SystemConfiguration', '-lc++']


def build_core():
    core.mkdir(parents=True, exist_ok=True)
    sources = [bridge / 'Generated/vox_bridge.swift', *sorted((repo / 'VoxCore').glob('*.swift'))]
    log = out / 'core.log'
    with log.open('w') as stream:
        # uniffi writes its bindings for Swift 5's checking, as the Xcode project builds them.
        built = subprocess.run(['xcrun', 'swiftc', '-swift-version', '5', '-parse-as-library', '-module-name', 'VoxCore',
                                '-emit-library', '-static', '-emit-module',
                                '-emit-module-path', str(core / 'VoxCore.swiftmodule'), '-I', str(bridge / 'headers'),
                                *map(str, sources), '-o', str(core / 'libVoxCore.a')],
                               cwd=repo, stdout=stream, stderr=subprocess.STDOUT)
    if built.returncode:
        print(log.read_text())
        raise SystemExit('VoxCore did not build: build the bridge first (mac/build-rust.sh)')


def check(item):
    name, sources = item
    if name in with_core:
        sources = [*sources, *linking_core]
    binary = out / name
    log = out / (name + '.log')
    with log.open('w') as stream:
        # Each step has its time: a check that waits for ever fails, and names itself.
        try:
            build = subprocess.run(['xcrun', 'swiftc', '-swift-version', '6', '-parse-as-library', *sources,
                                    '-o', str(binary)], cwd=repo, stdout=stream, stderr=subprocess.STDOUT, timeout=600)
            result = build.returncode
            for arguments in runs.get(name, [[]]):
                result = result or subprocess.run([str(binary), *arguments], cwd=repo, stdout=stream,
                                                  stderr=subprocess.STDOUT, timeout=120).returncode
        except subprocess.TimeoutExpired as expired:
            stream.write(f'\ntimed out after {expired.timeout} s: {expired.cmd[0]}\n')
            result = 1
    return name, result, log


# Where the app acts on what it observes rather than on a gesture: a write from there is the review's B1 (ARCHITECTURE.md,
# "Writes only from the person's actions").
observing = re.compile(r'\bdidSet\s*\{|\bwillSet\s*\{|\.onChange\(|\.task(\(id:[^{]*\))?\s*\{|\.onReceive\(|withObservationTracking|addObserver\(')
# An intent: the bridge's `act`, and the list's actions that make one.
acting = re.compile(r'\.act\(token:|\b(setFavorite|setArchived|toggleRead|setNotifications|leave|oneToOne)\(')


def intents():
    """No intent from an observer: `act(` and the list's actions never inside `onChange`, `didSet`, `.task`, an
    observer. The block is the braces opened on the observing line."""
    found = []
    for path in sorted((repo / 'VoxNubis').rglob('*.swift')):
        lines = path.read_text().splitlines()
        for number, line in enumerate(lines):
            if not observing.search(line) or line.lstrip().startswith('//'):
                continue
            depth, block = 0, []
            for later in lines[number:]:
                block.append(later)
                depth += later.count('{') - later.count('}')
                if depth <= 0 and '{' in ''.join(block):
                    break
            for offset, text in enumerate(block):
                if acting.search(text) and not text.lstrip().startswith('//'):
                    found.append(f'{path.relative_to(repo)}:{number + offset + 1}: {text.strip()}')
    log = out / 'intents.log'
    log.write_text('\n'.join(found) + '\n')
    return 'intents', 1 if found else 0, log


if with_core & cases.keys():
    build_core()
# The texts' tables beside the checks, where a program's own bundle has them (`translations`).
for tables in (bridge / 'Localization').glob('*.lproj'):
    shutil.copytree(tables, out / tables.name, dirs_exist_ok=True)
with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
    results = list(pool.map(check, cases.items()))
results.append(intents())
for name, result, log in results:
    print(f'{"FAIL" if result else "PASS"} {name}: {log.relative_to(repo)}')
    if result:
        print(log.read_text())
raise SystemExit(any(result for _, result, _ in results))
