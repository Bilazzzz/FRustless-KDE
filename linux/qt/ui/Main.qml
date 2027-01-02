import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

ApplicationWindow {
    id: win
    width: 1360
    height: 860
    minimumWidth: 960
    minimumHeight: 640
    color: '#0d1120'
    property var snapshot: ({})
    property var status: ({})
    property var settings: snapshot.settings || ({})
    property var catalog: bridge.translations(settings.language || 'en')
    property color accent: snapshot.accent?.base || '#60cdff'
    property var entries: snapshot.library || []
    property var monitors: snapshot.monitors || []
    property var monitorKeys: ['default'].concat(monitors.map(m => m.deviceName))
    property var monitorNames: [tr('displays.allDisplaysDefault', 'All Displays (Default)')].concat(monitors.map(m => m.label))
    property string monitor: settings.defaultMonitor || 'default'
    property string selected: ''
    property var current: entries.find(e => e.key === selected) || ({})
    property string page: 'installed'
    property string notice: ''
    property var trial: null
    property var picker: ({})
    property var progress: ({})
    property var discovery: ({})
    property int request: 0
    property var youtube: ({})
    property var tools: ({})
    property bool started: false
    property var changes: ({})
    property var effective: Object.assign({}, settings, changes)
    property string backgroundUrl: {
        const entry = entries.find(e => e.path === status.activePath);
        return win.preview(entry?.previewThumbUrl);
    }
    readonly property var presetValues: ({
            low: [15, 75, 50, false, 'off', false, false],
            medium: [24, 75, 75, true, 'medium', false, false],
            high: [30, 100, 100, true, 'high', true, true],
            ultra: [60, 100, 100, true, 'high', true, true]
        })
    readonly property var presetFields: ['targetFps', 'renderScalePercent', 'particleDensityPercent', 'bloomEnabled', 'shadowQuality', 'reflectionsEnabled', 'ssaoEnabled']
    function tr(key, fallback) {
        return catalog['linux.' + key] || catalog[key] || fallback;
    }
    function local(en, ru) {
        return settings.language === 'ru' ? ru : en;
    }
    function preview(url) {
        return url && (url.startsWith('frameui://localhost/preview/') || url.startsWith('frameui://localhost/browse/')) ? url : '';
    }
    function remote(url) {
        return url && url.startsWith('https://') ? url : '';
    }
    function hexColor(value) {
        if (/^#[a-fA-F0-9]{6}$/.test(value))
            return value;
        const v = String(value || '').split(/\s+/).map(v => Math.round(Math.min(1, Math.max(0, Number(v) || 0)) * 255).toString(16).padStart(2, '0'));
        return v.length >= 3 ? '#' + v.slice(0, 3).join('') : '#ffffff';
    }
    function cmd(name, payload) {
        bridge.send(Object.assign({}, payload || {}, {
            cmd: name
        }));
    }
    function notify(text) {
        notice = text || '';
        noticeTimer.restart();
    }
    function copyId(id) {
        if (id !== undefined && id !== null && String(id).length)
            notify(bridge.copyId(String(id)) ? (local('Copied ID: ', 'Скопирован ID: ') + id) : local('Cannot copy ID', 'Не удалось скопировать ID'));
    }
    Shortcut {
        sequences: [StandardKey.Copy]
        enabled: library.visible && !!win.current.id && !win.activeFocusItem?.hasOwnProperty('selectedText') && !wizard.visible
        onActivated: win.copyId(win.current.id)
    }
    function pasteImage() {
        const error = bridge.paste();
        if (error)
            notify(error);
    }
    function edit(key, value) {
        let out = Object.assign({}, changes);
        out[key] = value;
        if (key === 'qualityPreset' && presetValues[value])
            presetFields.forEach((k, i) => out[k] = presetValues[value][i]);
        if (presetFields.indexOf(key) >= 0)
            out.qualityPreset = 'custom';
        changes = out;
    }
    function snake(data) {
        let out = {};
        for (const k of Object.keys(data))
            out[k.replace(/[A-Z]/g, t => '_' + t.toLowerCase())] = data[k];
        return out;
    }
    function save() {
        if (!started)
            return;
        const data = snake(changes);
        for (const key of ['targetFps', 'masterVolume', 'muted', 'pauseOnFullscreen', 'pauseOnMaximized', 'pauseOnBatterySaver', 'highPerfGpu', 'extraLibraryDirs'])
            Object.assign(data, snake({
                [key]: effective[key]
            }));
        if (Object.keys(data).some(k => k.startsWith('playlist_'))) {
            cmd('savePlaylists', {
                playlists: settings.playlists || [],
                active_playlist_id: settings.activePlaylistId,
                change_on_start: effective.playlistChangeOnStart,
                interval_minutes: effective.playlistIntervalMinutes,
                favorites_only: effective.playlistFavoritesOnly,
                shuffle: effective.playlistShuffle
            });
        }
        cmd('saveSettings', data);
        changes = {};
    }
    function openPage(key) {
        page = key;
        if (key === 'youtube')
            cmd('checkYtdlp');
    }
    function message(name, v) {
        switch (name) {
        case 'ReceiveState':
            snapshot = v;
            status = v.status || {};
            if (!current.path)
                selected = (entries.find(e => e.path === status.activePath) || entries[0] || {}).key || '';
            if (v.toast)
                notify(v.toast.message);
            if (!started && settings.onboardingCompleted === false)
                wizard.open();
            started = true;
            break;
        case 'ReceiveStatus':
            status = v;
            break;
        case 'LibraryDetails':
            library.details.receive(v);
            break;
        case 'ReceiveTrial':
            trial = v;
            break;
        case 'Picker':
            picker = v;
            if (v.state === 'closed')
                pickerDialog.close();
            else
                pickerDialog.open();
            break;
        case 'ReceiveExternal':
        case 'ReceiveWorkshop':
            if ((v.query?.request ?? v.request) === request) {
                discovery = v;
                if (v.error)
                    notify(v.error);
            }
            break;
        case 'YouTubeStatus':
            tools = v;
            break;
        case 'YouTubePreview':
            youtube = v;
            if (v.error)
                notify(v.error);
            break;
        case 'ExternalDownloadProgress':
        case 'YouTubeProgress':
            progress = v;
            break;
        case 'ExternalDownloadDone':
        case 'YouTubeDone':
            progress = {};
            if (v.error)
                notify(v.error);
            break;
        }
    }
    function reading(key, unit, r = status.resources) {
        const x = r?.[key];
        return typeof x === 'number' ? x.toFixed(1) + unit : '—';
    }
    function resourceSummary() {
        const r = status.resources;
        const line = (label, m) => label + ' (' + m.processes + ') · CPU ' + reading('cpuPct', '%', m) + ' · GPU ' + reading('gpuPct', '%', m) + ' · DEC ' + reading('decoderPct', '%', m) + ' · RAM ' + reading('ramMib', ' MiB', m) + ' · VRAM ' + reading('vramMib', ' MiB', m);
        let lines = [];
        if (r?.total) {
            lines.push(line(tr('statusbar.wallpapers', 'Wallpapers'), r));
            lines.push(line(tr('statusbar.total', 'App including manager'), r.total));
            lines.push(tr('statusbar.decoder', 'DEC is separate from graphics. Shared buffers may be counted by several DRM clients.'));
        }
        lines.push(tr('statusbar.workerResources', 'Wallpaper processes only · CPU: all logical CPUs · RAM: PSS or RSS · VRAM: resident · —: unavailable.'));
        return lines.join('\n');
    }
    Connections {
        target: bridge
        function onMessage(name, data) {
            win.message(name, JSON.parse(data));
        }
        function onTest(action) {
            if (!action)
                return;
            if (action === 'wizard')
                wizard.open();
            else if (action === 'dismiss')
                wizard.close();
            else if (action === 'testSave') {
                settingsPage.item.testPress('qualityPreset', 'medium');
                settingsPage.item.testPress('sceneAa', 'msaa4x');
                settingsPage.item.testPress('graphicsApi', 'opengl');
                settingsPage.item.testPress('targetFps', 60);
                win.edit('playlistShuffle', true);
                win.save();
            } else if (action.startsWith('yt:')) {
                otherPage.item.test(action.slice(3));
            } else if (action.startsWith('pane:')) {
                win.page = 'settings';
                settingsPage.item.pane = action.slice(5);
            } else if (action.startsWith('lib:'))
                library.test(action.slice(4));
            else
                win.openPage(action);
            testReport.restart();
        }
    }
    Timer {
        id: testReport
        interval: 350
        onTriggered: win.cmd('testReport', {
            page: win.page,
            pane: settingsPage.item?.pane || '',
            library: library.stats(),
            lang: win.settings.language,
            ready: win.started && (library.visible || (win.page === 'settings' ? settingsPage.status : otherPage.status) === Loader.Ready),
            notice: win.notice,
            yt: win.page === 'youtube' ? [otherPage.item?.installed, otherPage.item?.canSave, otherPage.item?.video?.title] : [],
            renderer: library.GraphicsInfo.api,
            metrics: win.resourceSummary()
        })
    }
    Timer {
        id: noticeTimer
        interval: 4000
        onTriggered: win.notice = ''
    }
    Shortcut {
        sequences: [StandardKey.Paste]
        enabled: library.visible && !win.activeFocusItem?.hasOwnProperty('selectedText')
        onActivated: win.pasteImage()
    }
    Shortcut {
        sequence: 'Ctrl+F'
        enabled: library.visible
        onActivated: library.test('focus')
    }
    Shortcut {
        sequence: 'F5'
        onActivated: library.refresh()
    }
    background: Rectangle {
        color: '#131831'
        Image {
            id: under
            anchors.fill: parent
            fillMode: Image.Stretch
            sourceSize: Qt.size(20, 12)
            smooth: true
            opacity: 0.52
        }
        Image {
            id: over
            anchors.fill: parent
            fillMode: Image.Stretch
            sourceSize: Qt.size(20, 12)
            smooth: true
            opacity: 0.52
            asynchronous: true
            source: win.backgroundUrl
            onStatusChanged: if (status === Image.Ready) {
                fade.restart();
            }
            NumberAnimation {
                id: fade
                target: over
                property: 'opacity'
                from: 0
                to: 0.52
                duration: 390
                onFinished: {
                    under.source = over.source;
                    over.opacity = 0;
                }
            }
        }
        Rectangle {
            anchors.fill: parent
            color: '#640c1024'
        }
    }
    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        anchors.topMargin: 10
        spacing: 10
        Tile {
            Layout.fillWidth: true
            Layout.preferredHeight: 50
            radius: 13
            color: '#a81a1d2b'
            RowLayout {
                anchors.fill: parent
                anchors.margins: 8
                spacing: 3
                Repeater {
                    model: ['installed', 'discover', 'favorites', 'music', 'youtube']
                    ActionButton {
                        required property string modelData
                        required property int index
                        text: ['▣', '◎', '☆', '♫', '▻'][index] + (win.width < 1110 && !selected ? '' : '  ' + win.tr('nav.' + modelData, ['Installed', 'Discover', 'Favorites', 'Music', 'YouTube'][index])) + (index === 0 && win.width >= 1180 ? '   ' + win.entries.length : '')
                        tip: win.tr('nav.' + modelData, ['Installed', 'Discover', 'Favorites', 'Music', 'YouTube'][index])
                        selected: win.page === modelData
                        onClicked: win.openPage(modelData)
                        Layout.maximumWidth: win.width < 1210 ? 120 : 166
                    }
                }
                Item {
                    Layout.fillWidth: true
                }
                Caption {
                    visible: win.width >= 1310
                    Layout.maximumWidth: 128
                    text: win.status.workerCount ? '●  ' + win.tr(win.status.paused ? 'status.paused' : 'status.activeWallpaper', win.status.paused ? 'Paused' : 'Active Wallpaper') : win.tr('status.stopped', 'Stopped')
                    color: win.status.workerCount ? '#9be6aa' : '#b3b7c3'
                    subtle: true
                }
                Repeater {
                    model: ['togglePause', 'toggleMute', 'reloadWallpaper', 'nextWallpaper']
                    ActionButton {
                        required property string modelData
                        required property int index
                        text: [win.status.paused ? '▶' : 'Ⅱ', win.status.muted ? '♩×' : '♩', '↻', '▸|'][index]
                        implicitWidth: 31
                        tip: [win.tr('settings.hotkey.pause', 'Pause'), win.tr('settings.hotkey.mute', 'Mute'), win.tr('common.refresh', 'Refresh'), win.tr('common.next', 'Next')][index]
                        onClicked: win.cmd(modelData)
                    }
                }
                ActionButton {
                    text: win.width < 1190 ? '+' : '+ ' + win.local('Import', 'Импорт') + ' ⌄'
                    onClicked: importMenu.open()
                    Menu {
                        id: importMenu
                        y: parent.height
                        width: 254
                        MenuItem {
                            text: win.local('Import file…', 'Импорт файла…')
                            onTriggered: win.cmd('importWallpaperFile')
                        }
                        MenuItem {
                            text: win.local('Import project folder…', 'Импорт папки проекта…')
                            onTriggered: win.cmd('importWallpaperFolder')
                        }
                        MenuItem {
                            text: win.tr('picker.dialogTitle', 'Browse folder…')
                            onTriggered: win.cmd('picker', {
                                action: {
                                    op: 'choose'
                                }
                            })
                        }
                        MenuItem {
                            text: win.local('Paste image', 'Вставить изображение') + '   Ctrl+V'
                            onTriggered: win.pasteImage()
                        }
                        MenuItem {
                            text: win.tr('settings.weImportButton', 'Import from Wallpaper Engine')
                            onTriggered: win.cmd('importWallpaperEngine')
                        }
                    }
                }
                ActionButton {
                    text: '▤  ' + win.tr('nav.displays', 'Displays')
                    selected: win.page === 'displays'
                    onClicked: win.openPage('displays')
                }
                ActionButton {
                    text: '⚙  ' + win.tr('nav.settings', 'Settings')
                    selected: win.page === 'settings'
                    onClicked: win.openPage('settings')
                }
            }
        }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Library {
                id: library
                anchors.fill: parent
                visible: win.page === 'installed' || win.page === 'favorites'
            }
            Loader {
                id: settingsPage
                anchors.fill: parent
                active: win.page === 'settings'
                source: 'SettingsPage.qml'
            }
            Loader {
                id: otherPage
                anchors.fill: parent
                active: !library.visible && win.page !== 'settings'
                source: win.page === 'discover' ? 'Discover.qml' : win.page === 'music' ? 'Music.qml' : win.page === 'youtube' ? 'YouTube.qml' : 'Displays.qml'
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 22
            spacing: 17
            Caption {
                subtle: true
                text: win.entries.length + ' ' + win.tr('nav.installed', 'installed') + ' · ' + win.monitors.length + ' ' + win.tr('nav.displays', 'displays')
            }
            Row {
                id: resources
                spacing: 17
                visible: !!win.status.workerCount
                Repeater {
                    model: ['CPU', 'GPU', 'RAM', 'VRAM']
                    Caption {
                        required property int index
                        required property string modelData
                        subtle: true
                        text: modelData + '  ' + win.reading(['cpuPct', 'gpuPct', 'ramMib', 'vramMib'][index], index < 2 ? '%' : ' MiB')
                    }
                }
                HoverHandler {
                    id: metricsHover
                }
                ToolTip {
                    id: summary
                    delay: 450
                    visible: metricsHover.hovered && win.active
                    width: Math.min(win.width - 60, 750)
                    contentItem: Caption {
                        text: summary.visible ? win.resourceSummary() : ''
                        wrapMode: Text.WordWrap
                    }
                    background: Tile {
                        color: '#24283a'
                    }
                }
            }
            Caption {
                Layout.fillWidth: true
                subtle: true
                horizontalAlignment: Text.AlignRight
                text: win.notice || win.status.lastError || win.status.activeTitle || ''
            }
        }
    }
    DropArea {
        anchors.fill: parent
        keys: ['text/uri-list']
        onDropped: drop => {
            bridge.drop(drop.urls);
            drop.acceptProposedAction();
        }
        Rectangle {
            anchors.fill: parent
            color: '#c0101623'
            visible: parent.containsDrag
            border.color: win.accent
            radius: 14
            Caption {
                anchors.centerIn: parent
                heading: true
                text: win.local('Drop to import', 'Отпусти для импорта')
            }
        }
    }
    Tile {
        visible: !!win.trial
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottomMargin: 36
        width: trialRow.implicitWidth + 24
        height: 56
        color: '#262c3d'
        Row {
            id: trialRow
            anchors.centerIn: parent
            spacing: 8
            Caption {
                text: (win.trial?.title || '') + '  ' + (win.trial?.secondsLeft || '')
                height: 32
                width: 220
            }
            ActionButton {
                text: win.local('Keep', 'Оставить')
                primary: true
                onClicked: win.cmd('tryKeep', {
                    id: win.trial.id
                })
            }
            ActionButton {
                text: win.local('Go back', 'Вернуть')
                onClicked: win.cmd('tryGoBack', {
                    id: win.trial.id
                })
            }
        }
    }
    Wizard {
        id: wizard
    }
    Picker {
        id: pickerDialog
    }
}
