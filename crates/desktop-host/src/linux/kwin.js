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
function covers(frame, area, tolerance = 1) {
    return area && area.width > 0 && area.height > 0 && frame.x <= area.x + tolerance &&
        frame.y <= area.y + tolerance && frame.x + frame.width >= area.x + area.width - tolerance &&
        frame.y + frame.height >= area.y + area.height - tolerance;
}
function publish() {
    const outputs = Object.create(null);
    let focus = null;
    for (const w of workspace.windowList()) {
        try {
            if (!current(w)) continue;
            const name = w.output.name;
            // Full maximize is horizontal | vertical. Older KWin versions lack
            // maximizeMode; compare the frame (including decorations) to the work area.
            // KWin tiling and client-side borders can leave a narrow rim on all
            // four sides without setting maximizeMode. Use logical units and keep
            // the tighter test for dialogs, partial maximization and fullscreen.
            const area = !w.fullScreen && workspace.clientArea(KWin.MaximizeArea, w);
            const rim = area && w.normalWindow && !w.dialog && !w.maximizeMode
                ? Math.max(1, Math.min(16, Math.min(area.width, area.height) / 64)) : 1;
            const maximized = w.maximizeMode === 3 || covers(w.frameGeometry, area, rim);
            const full = w.fullScreen || (!maximized && covers(w.frameGeometry, w.output.geometry));
            if (full || maximized) {
                const state = outputs[name] || (outputs[name] = [name, false, false]);
                state[1] = state[1] || full;
                state[2] = state[2] || maximized;
            }
            if (w.active && (reportFocus || full || maximized))
                focus = [name, full, maximized, reportFocus ? Math.max(0, w.pid) : 0];
        } catch (_) { /* A just-destroyed window must not hide the rest. */ }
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
    listen(w, ['minimizedChanged', 'fullScreenChanged', 'maximizedChanged', 'maximizeModeChanged', 'hiddenChanged',
        'hiddenByShowDesktopChanged', 'desktopsChanged', 'activitiesChanged', 'outputChanged',
        'frameGeometryChanged', 'windowShown', 'windowHidden'], publish);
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
    'currentActivityChanged', 'showingDesktopChanged', 'clientAreasChanged', 'screensChanged', 'virtualScreenGeometryChanged'], publish);
publish();

// One outstanding request per live script. Retry a full snapshot, including
// when its payload matches the previous send (e.g. a lost D-Bus message).
function refresh() {
    callDBus(destination, '/Coverage', 'io.github.Bilazzzz.FRUSTless.Coverage', 'Refresh', function(alive) {
        if (alive !== true) return;
        last = '';
        publish();
        refresh();
    });
}
refresh();
