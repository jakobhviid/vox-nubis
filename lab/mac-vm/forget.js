// Leaves a Vox Nubis app on the macOS test VM as if it had never run, through its own Settings, as a person would:
// Open at Login turned off (Settings, General), every account but the last removed (Settings, Accounts, − and Remove)
// and the last signed out (− and Sign Out), which revokes each app password and forgets each Keychain item. For an
// app that takes no launch arguments (a release: vm.sh reset uses `-loginItem off` and `-forgetKeychain YES` with a
// Dev build); the data-protection Keychain is the app's alone, so nothing outside it can clear its items (the
// mac-test-vm skill).
//
//   osascript -l JavaScript forget.js <app path> <process name>
function run(argv) {
  const [path, processName] = argv;
  const systemEvents = Application('System Events');
  const app = Application(path);
  app.activate();
  const process = systemEvents.processes.byName(processName);
  const said = [];

  // Waits for `test` to give something, up to `seconds`.
  function until(seconds, test) {
    for (let waited = 0; waited < seconds * 10; waited++) {
      try {
        const result = test();
        if (result) return result;
      } catch (error) {}
      delay(0.1);
    }
    return null;
  }
  function read(element, attribute) {
    try { return element[attribute](); } catch (error) { return null; }
  }
  // The first element under `root` that `matches`, depth first.
  function find(root, matches, depth = 0) {
    if (depth > 25) return null;
    let children = [];
    try { children = root.uiElements(); } catch (error) {}
    for (const child of children) {
      if (matches(child)) return child;
      const found = find(child, matches, depth + 1);
      if (found) return found;
    }
    return null;
  }
  // SwiftUI keeps an icon button's accessibility label where System Events cannot read it; its tooltip (help) it can.
  const labelled = (role, text) => element => read(element, 'role') === role &&
    [read(element, 'name'), read(element, 'description'), read(element, 'help')]
      .some(label => typeof label === 'string' && label.startsWith(text));
  // The Settings window: it is named for its tab.
  const tabs = ['General', 'Accounts', 'Notifications', 'Audio and Video', 'Appearance', 'Privacy', 'AI Agents'];
  function settings() {
    return process.windows().find(window => tabs.includes(read(window, 'name'))) || null;
  }

  until(10, () => process.frontmost());
  let window = settings();
  if (!window) {
    systemEvents.keystroke(',', { using: 'command down' });
    window = until(10, settings);
  }
  if (!window) throw new Error('no Settings window');

  find(window, labelled('AXButton', 'General')).click();
  const openAtLogin = until(5, () => find(settings(), labelled('AXCheckBox', 'Open at Login')));
  if (!openAtLogin) throw new Error('no Open at Login switch in Settings, General');
  if (read(openAtLogin, 'value') === 1) {
    openAtLogin.click();
    said.push('Open at Login turned off');
  } else {
    said.push('Open at Login was off');
  }

  find(settings(), labelled('AXButton', 'Accounts')).click();
  // With more than one account, − is Remove Account… and asks "Remove …?" with Remove: each account but the last goes
  // that way (its app password revoked, its Keychain item forgotten), and the last is signed out.
  const rows = () => {
    let count = 0;
    (function walk(root, depth) {
      if (depth > 25) return;
      let children = [];
      try { children = root.uiElements(); } catch (error) {}
      for (const child of children) {
        if (read(child, 'role') === 'AXRow') count++;
        walk(child, depth + 1);
      }
    })(settings(), 0);
    return count;
  };
  let removed = 0;
  for (let round = 0; round < 10; round++) {
    const remove = until(5, () => find(settings(), labelled('AXButton', 'Remove Account')) || find(settings(), labelled('AXButton', 'Sign Out')));
    if (!remove) throw new Error('no Remove Account or Sign Out button in Settings, Accounts');
    if (!labelled('AXButton', 'Remove Account')(remove)) break;
    if (!read(remove, 'enabled')) throw new Error('Remove Account is dimmed in Settings, Accounts');
    const before = rows();
    remove.click();
    const answer = until(5, () => {
      const sheet = find(settings(), element => read(element, 'role') === 'AXSheet');
      return sheet && find(sheet, labelled('AXButton', 'Remove'));
    });
    if (!answer) throw new Error('the Remove question did not come');
    answer.click();
    if (!until(20, () => rows() < before)) throw new Error('an account was not removed in 20 s');
    removed++;
  }
  if (removed > 0) said.push(`${removed} account${removed === 1 ? '' : 's'} removed: app passwords revoked and Keychain items forgotten`);

  const minus = until(5, () => find(settings(), labelled('AXButton', 'Sign Out')));
  if (!minus) throw new Error('no Sign Out button in Settings, Accounts');
  if (read(minus, 'enabled')) {
    minus.click();
    // The question is a sheet on the Settings window, with Cancel and Sign Out.
    const answer = until(5, () => {
      const sheet = find(settings(), element => read(element, 'role') === 'AXSheet');
      return sheet && find(sheet, labelled('AXButton', 'Sign Out'));
    });
    if (!answer) throw new Error('the Sign Out question did not come');
    answer.click();
    const out = until(20, () => {
      const button = find(settings(), labelled('AXButton', 'Sign Out'));
      return button && !read(button, 'enabled');
    });
    said.push(out ? 'signed out: its app password revoked and its Keychain item forgotten' : 'Sign Out did not finish in 20 s');
  } else {
    said.push('not signed in');
  }
  return said.join('; ');
}
