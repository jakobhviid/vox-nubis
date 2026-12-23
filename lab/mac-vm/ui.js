// The accessibility tree of an app's windows on the macOS test VM, through System Events (lab/mac-vm/vm.sh ui and
// press). Positions are the centres of elements in the coordinates of vm.sh's screenshots: the screen's points
// halved.
//
//   osascript -l JavaScript ui.js dump <process>              one line per named element: role "label" @x,y
//   osascript -l JavaScript ui.js press <process> <label>     press the first element whose label contains <label>
//                                                             (case-insensitive) with AXPress, or print its centre
//                                                             for a click when it is no control
//   osascript -l JavaScript ui.js window <process>            the id of its front window on screen, for screencapture -l
function run(argv) {
  const [mode, processName, wanted] = argv;
  if (mode === 'window') {
    ObjC.import('CoreGraphics');
    // kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements
    const windows = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(1 | 16, 0)));
    const front = windows.find(window => window.kCGWindowOwnerName === processName && window.kCGWindowLayer === 0);
    return front ? front.kCGWindowNumber : 0;
  }
  const systemEvents = Application('System Events');
  const process = systemEvents.processes.byName(processName);
  // Role descriptions that only say what an element is, never which one.
  const generic = new Set(['group', 'cell', 'outline row', 'row', 'scroll area', 'split group', 'text', 'image',
    'button', 'standard window', 'heading', 'toolbar', 'table', 'outline', 'list', 'collection', 'scroll bar',
    'value indicator', 'splitter', 'radio group', 'tab group', 'menu button', 'pop up button', 'text field',
    'secure text field', 'link', 'radio button', 'check box', 'slider']);
  const controls = new Set(['AXButton', 'AXTextField', 'AXCheckBox', 'AXRadioButton', 'AXPopUpButton',
    'AXMenuButton', 'AXSlider', 'AXLink']);
  const pressable = new Set(['AXButton', 'AXCheckBox', 'AXRadioButton', 'AXPopUpButton', 'AXMenuButton', 'AXLink',
    'AXMenuItem']);
  const lines = [];
  let found = null;

  function label(element) {
    const parts = [];
    for (const read of [() => element.name(), () => element.description(), () => element.value(),
      () => element.help(), () => element.attributes.byName('AXPlaceholderValue').value()]) {
      try {
        const text = read();
        if (typeof text === 'string' && text.trim() && !generic.has(text) && !parts.includes(text)) parts.push(text);
      } catch (error) {}
    }
    return parts.join(' | ');
  }

  function walk(element, depth) {
    if (depth > 30 || lines.length > 600 || found) return;
    let role = '', position = null, size = null;
    try { role = element.role(); } catch (error) {}
    try { position = element.position(); size = element.size(); } catch (error) {}
    // A control without a label System Events can read (SwiftUI's prominent buttons keep theirs in
    // AXAttributedDescription, which it cannot) is listed anyway, to be clicked at its centre.
    const text = label(element) || (controls.has(role) ? '(no label)' : '');
    if (text && position) {
      const centreX = Math.round((position[0] + size[0] / 2) / 2);
      const centreY = Math.round((position[1] + size[1] / 2) / 2);
      if (mode === 'press' && text !== '(no label)' && text.toLowerCase().includes(wanted.toLowerCase())) {
        found = { element, role, text, centreX, centreY };
        return;
      }
      lines.push(`${'  '.repeat(Math.min(depth, 10))}${role.replace(/^AX/, '')} "${text}" @${centreX},${centreY}`);
    }
    let children = [];
    try { children = element.uiElements(); } catch (error) {}
    for (const child of children) walk(child, depth + 1);
  }

  for (const window of process.windows()) walk(window, 0);
  if (mode === 'dump') return lines.join('\n');
  if (!found) throw new Error(`no element whose label contains "${wanted}"`);
  // AXPress on a label succeeds and does nothing, so only controls are pressed; the rest are clicked.
  if (!pressable.has(found.role)) return `click ${found.centreX} ${found.centreY}`;
  try {
    found.element.actions.byName('AXPress').perform();
    return `pressed ${found.role.replace(/^AX/, '')} "${found.text}" @${found.centreX},${found.centreY}`;
  } catch (error) {
    return `click ${found.centreX} ${found.centreY}`;
  }
}
