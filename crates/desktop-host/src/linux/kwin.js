// Session-only observer. KWin has the real windows; the wallpaper itself only sees
// the private Wayland compositor hosted inside the Plasma wallpaper plugin.
const destination = @BUS@;
const plugin = @PLUGIN@;
const reportFocus = @FOCUS@;
let last = '';
let sequence = 0;

function current(w) {
    if (!w.output || w.deleted || w.minimized || w.hidden || w.hiddenByShowDesktop ||
        w.desktopWindow || w.dock || w.splash || w.notification || w.popupWindow ||
        (!w.normalWindow && !w.dialog && !w.fullScreen)) return false;
    const desktop = typeof workspace.currentDesktopForScreen === 'function'
        ? workspace.currentDesktopForScreen(w.output) : workspace.currentDesktop;
    return (!w.desktops.length || w.desktops.some(d => d.id === desktop.id)) &&
        (!w.activities.length || w.activities.includes(workspace.currentActivity));
}
function covers(frame, area) {
    return area && area.width > 0 && area.height > 0 && frame.x <= area.x + 1 &&
        frame.y <= area.y + 1 && frame.x + frame.width >= area.x + area.width - 1 &&
        frame.y + frame.height >= area.y + area.height - 1;
}
function publish() {
    const outputs = Object.create(null);
    let focus = null;
    for (const w of workspace.windowList()) {
        if (!current(w)) continue;
        const name = w.output.name;
        // Full maximize is horizontal | vertical. Older KWin versions lack
        // maximizeMode; compare the frame (including decorations) to the work area.
        const maximized = w.maximizeMode === 3 || (!w.fullScreen &&
            covers(w.frameGeometry, workspace.clientArea(KWin.MaximizeArea, w)));
        const full = w.fullScreen || (!maximized && covers(w.frameGeometry, w.output.geometry));
        if (full || maximized) {
            const state = outputs[name] || (outputs[name] = [name, false, false]);
            state[1] = state[1] || full;
            state[2] = state[2] || maximized;
        }
        if (w.active && (reportFocus || full || maximized))
            focus = [name, full, maximized, reportFocus ? Math.max(0, w.pid) : 0];
    }
    const payload = JSON.stringify([Object.values(outputs), focus]);
    if (payload === last) return;
    last = payload;
    callDBus(destination, '/Coverage', 'io.github.Bilazzzz.FRUSTless.Coverage', 'Changed',
        String(++sequence), payload);
}
function listen(obj, keys, slot) {
    for (const key of keys) {
        if (obj[key] && obj[key].connect) obj[key].connect(slot);
    }
}
function watch(w) {
    listen(w, ['minimizedChanged', 'fullScreenChanged', 'maximizedChanged', 'hiddenChanged',
        'hiddenByShowDesktopChanged', 'desktopsChanged', 'activitiesChanged', 'outputChanged',
        'frameGeometryChanged'], publish);
}
workspace.windowList().forEach(watch);
workspace.windowAdded.connect(function(w) {
    watch(w);
    publish();
    // A worker killed without running its destructor must not leave callbacks behind.
    callDBus('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
        'NameHasOwner', destination, function(alive) {
            if (alive === false) callDBus('org.kde.KWin', '/Scripting',
                'org.kde.kwin.Scripting', 'unloadScript', plugin);
        });
});
listen(workspace, ['windowRemoved', 'windowActivated', 'currentDesktopChanged',
    'currentActivityChanged', 'clientAreasChanged', 'screensChanged', 'virtualScreenGeometryChanged'], publish);
publish();
