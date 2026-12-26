// Lets an app post notifications on the macOS test VM (lab/mac-vm/vm.sh allow-notifications), whether or not it
// has been asked before. macOS keeps the answer by bundle ID in usernoted, across a deletion of the app (vm.sh reset),
// so an app that was answered once (or had Don't Allow) never asks again:
// - the first time the app asks, macOS shows the prompt as a notification of its own, "“APP” Notifications", whose
//   Allow is an action of it in NotificationCenter's window, which System Events performs (a click on a hovered button
//   does not show; the mac-test-vm skill, "Traps");
// - with no prompt, System Settings' pane for the app (Notifications, the app), opened by its URL, has the switch
//   Allow notifications, which is turned on.
//
//   osascript -l JavaScript allow.js <app name> <bundle ID> <seconds>   waits up to <seconds> for the prompt
function run(argv) {
  const [appName, bundleId, seconds] = argv;
  const systemEvents = Application('System Events');
  const center = systemEvents.processes.byName('NotificationCenter');
  const title = `“${appName}” Notifications`;
  function read(element, attribute) {
    try { return element[attribute](); } catch (error) { return null; }
  }
  function find(element, matches, depth = 0) {
    if (depth > 25) return null;
    let children = [];
    try { children = element.uiElements(); } catch (error) {}
    for (const child of children) {
      if (matches(child)) return child;
      const found = find(child, matches, depth + 1);
      if (found) return found;
    }
    return null;
  }
  const isPrompt = element => {
    try { return element.staticTexts().some(text => (text.value() || text.name()) === title); } catch (error) { return false; }
  };

  for (let waited = 0; waited <= Number(seconds) * 2; waited++) {
    let prompt = null;
    try { for (const window of center.windows()) { prompt = prompt || (isPrompt(window) ? window : find(window, isPrompt)); } } catch (error) {}
    if (prompt) {
      const allow = prompt.actions().find(action => action.description() === 'Allow');
      if (!allow) throw new Error(`the prompt has no Allow: ${prompt.actions().map(action => action.description()).join(', ')}`);
      allow.perform();
      return `${appName}: notifications allowed at its prompt`;
    }
    delay(0.5);
  }

  // Asked before: its pane in System Settings.
  const app = Application.currentApplication();
  app.includeStandardAdditions = true;
  app.doShellScript(`open 'x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=${bundleId}'`);
  const settings = systemEvents.processes.byName('System Settings');
  let toggle = null;
  for (let waited = 0; waited < 30 && !toggle; waited++) {
    delay(0.5);
    try {
      const window = settings.windows()[0];
      const pane = window && find(window, element => read(element, 'role') === 'AXStaticText' && read(element, 'value') === appName);
      toggle = pane && find(window, element => read(element, 'role') === 'AXCheckBox' && read(element, 'name') === 'Allow notifications');
    } catch (error) {}
  }
  if (!toggle) throw new Error(`no prompt of ${appName} in ${seconds} s, and System Settings has no Allow notifications for ${bundleId} (has the app asked yet?)`);
  let said = `${appName}: notifications were allowed in System Settings`;
  if (read(toggle, 'value') !== 1) {
    toggle.click();
    delay(0.5);
    said = read(toggle, 'value') === 1 ? `${appName}: notifications allowed in System Settings` : `${appName}: the switch in System Settings did not turn on`;
  }
  Application('System Settings').quit();
  return said;
}
