// Run the actual observer with plain KWin-shaped objects. No compositor required.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {runInNewContext} from 'node:vm';

const source = readFileSync(new URL('../../../crates/desktop-host/src/linux/kwin.js', import.meta.url), 'utf8')
    .replace('@BUS@', '"observer"').replace('@PLUGIN@', '"test"').replace('@FOCUS@', 'false');
const output = {name: 'HDMI', geometry: {x: 1920, y: 0, width: 1920, height: 1080}};
let work = {x: 1920, y: 32, width: 1920, height: 1048}; // room for the top panel
const inset = n => ({x: work.x + n, y: work.y + n, width: work.width - 2*n, height: work.height - 2*n});
const signal = () => ({connect(slot) {this.emit = slot;}});
const w = {output, normalWindow: true, desktops: [], activities: [], frameGeometry: inset(8),
    frameGeometryChanged: signal(), minimizedChanged: signal(), maximizeModeChanged: signal()};
const workspace = {windowList: () => [w], clientArea: () => work, windowAdded: signal(),
    currentDesktop: {id: 'one'}, clientAreasChanged: signal()};
let covered;
runInNewContext(source, {workspace, KWin: {MaximizeArea: 1}, callDBus(...args) {
    covered = JSON.parse(args.at(-1))[0];
}});
const paused = [['HDMI', false, true]];
assert.deepEqual(covered, paused, 'already covered at worker startup');
w.minimized = true;
w.minimizedChanged.emit();
assert.deepEqual(covered, []);
w.minimized = false;
w.minimizedChanged.emit();
assert.deepEqual(covered, paused);
for (const excluded of [{dialog:true}, {dock:true}, {hidden:true}, {maximizeMode:1},
    {desktops:[{id:'two'}]}, {frameGeometry:inset(65)}, {frameGeometry:{...work, width:960}}]) {
    const original = {...w};
    Object.assign(w, excluded);
    w.frameGeometryChanged.emit();
    assert.deepEqual(covered, [], JSON.stringify(excluded));
    for (const key in excluded) w[key] = original[key];
    w.frameGeometryChanged.emit();
    assert.deepEqual(covered, paused);
}
work = {...work, y: 0, height: 1080};
workspace.clientAreasChanged.emit();
assert.deepEqual(covered, []);
w.maximizeMode = 3;
w.maximizeModeChanged.emit();
assert.deepEqual(covered, paused);
w.maximizeMode = 0;
w.fullScreen = true;
w.frameGeometryChanged.emit();
assert.deepEqual(covered, [['HDMI', true, false]]);
