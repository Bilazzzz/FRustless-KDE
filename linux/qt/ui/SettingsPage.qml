import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Tile {
    id: box
    color: '#c6171b2b'
    radius: 14
    property string pane: 'quality'
    property var table: ({
            quality: [['qualityPreset', 'Quality preset', ['low', 'medium', 'high', 'ultra', 'custom']], ['graphicsApi', 'Graphics API', ['vulkan', 'opengl'], ['Vulkan', 'OpenGL']], ['sceneAa', 'Anti-aliasing', ['off', 'fxaa', 'msaa2x', 'msaa4x', 'msaa8x'], [win.local('Off', 'Выкл.'), 'FXAA', 'MSAA 2×', 'MSAA 4×', 'MSAA 8×']], ['targetFps', 'Frame rate', 1, 240], ['renderScalePercent', 'Resolution', [50, 75, 100], ['50%', '75%', '100%'], 'renderResolution'], ['particleDensityPercent', 'Particle density', [50, 75, 100], ['50%', '75%', '100%'], 'particleDensity'], ['shadowQuality', 'Shadow quality', ['off', 'medium', 'high']], ['bloomEnabled', 'Bloom', null, null, 'bloom'], ['reflectionsEnabled', 'Reflections', null, null, 'reflections'], ['ssaoEnabled', 'SSAO', null, null, 'ssao'], ['highPerfGpu', 'High performance GPU', null, null, 'gpuDedicated'], ['parallaxOff', 'Parallax', null, null, 'parallax', true], ['soundReactionOff', 'Audio response', null, null, 'soundReaction', true]],
            playback: [['masterVolume', 'Master volume', 0, 100], ['muted', 'Mute all', null, null, 'muteAll'], ['muteOnOtherAudio', 'Mute when other audio is playing', null, null, 'muteOtherAudio'], ['pauseOnFullscreen', 'Pause on fullscreen', null, null, 'pauseFullscreen'], ['pauseOnMaximized', 'Pause on maximized windows', null, null, 'pauseMaximized'], ['pauseOnBattery', 'Pause on battery', null, null, 'pauseBattery'], ['pauseOnBatterySaver', 'Pause on battery saver', null, null, 'pauseBatterySaver'], ['pauseFreeMemory', 'Release memory when paused']],
            playlists: [['playlistIntervalMinutes', 'Rotate (minutes)', 0, 1440, 'rotateAuto'], ['playlistFavoritesOnly', 'Favorites only', null, null, 'favoritesOnly'], ['playlistShuffle', 'Shuffle', null, null, 'shuffleOrder'], ['playlistChangeOnStart', 'Change on start', null, null, 'changeOnStart']],
            system: [['language', 'Language', ['en', 'ru', 'tr', 'es', 'ar', 'fa', 'zh-CN'], ['English', 'Русский', 'Türkçe', 'Español', 'العربية', 'فارسی', '简体中文']], ['closeToTray', 'Close to tray', null, null, 'minimizeTray'], ['startAtLogin', 'Start at login'], ['checkForUpdates', 'Check for updates', null, null, 'checkUpdates'], ['allowWebRedirects', 'Allow HTTPS redirects in web wallpapers'], ['allowWebPointerInput', 'Allow clicks on web wallpapers'], ['globalHotkeysEnabled', 'Global shortcuts', null, null, 'enableHotkeys'], ['youtubeProxy', 'YouTube proxy'], ['weAssetsOverride', 'Wallpaper Engine assets', null, null, 'weAssetsFolder']]
        })
    function testPress(key, value) {
        for (let i = 0; i < controls.count; ++i) {
            const field = controls.itemAt(i).field;
            if (field.key === key)
                return field.testPress(value);
        }
        return false;
    }
    function saveGroups(folder, items, active) {
        if (folder)
            win.cmd('saveFolders', {
                folders: items,
                hide_in_all: win.settings.hideFolderedInAll
            });
        else
            win.cmd('savePlaylists', {
                playlists: items,
                active_playlist_id: active ?? win.settings.activePlaylistId,
                change_on_start: win.effective.playlistChangeOnStart
            });
    }
    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 18
        spacing: 12
        Caption {
            heading: true
            text: win.tr('settings.title', 'Settings')
            font.pixelSize: 17
        }
        Tile {
            Layout.fillWidth: true
            Layout.preferredHeight: 52
            RowLayout {
                anchors.fill: parent
                anchors.margins: 5
                spacing: 6
                Repeater {
                    model: ['quality', 'playback', 'playlists', 'system']
                    ActionButton {
                        required property string modelData
                        required property int index
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        Layout.fillHeight: true
                        font.pixelSize: 13
                        text: win.tr(modelData === 'playlists' ? 'settings.playlists' : 'settings.tab.' + modelData, ['Quality', 'Playback', 'Playlists', 'System'][index])
                        selected: box.pane === modelData
                        onClicked: {
                            box.pane = modelData;
                            scroll.contentItem.contentY = 0;
                        }
                    }
                }
            }
        }
        ScrollView {
            id: scroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            contentWidth: availableWidth
            Column {
                width: Math.min(scroll.availableWidth - 16, 1120)
                x: (scroll.availableWidth - width) / 2
                spacing: 5
                Repeater {
                    id: controls
                    model: box.table[box.pane]
                    Column {
                        id: entry
                        property alias field: control
                        required property var modelData
                        width: parent.width
                        spacing: 6
                        readonly property var group: ({
                                qualityPreset: 'graphics',
                                highPerfGpu: 'display',
                                masterVolume: 'audio',
                                pauseOnFullscreen: 'pausePower',
                                playlistIntervalMinutes: 'autoCycle',
                                language: 'language',
                                closeToTray: 'windowStartup',
                                checkForUpdates: 'updates',
                                globalHotkeysEnabled: 'hotkeys',
                                weAssetsOverride: 'library'
                            })[modelData[0]]
                        Caption {
                            visible: !!entry.group
                            topPadding: 9
                            bottomPadding: 2
                            font.weight: Font.DemiBold
                            text: entry.group ? win.tr('settings.group.' + entry.group, entry.group) : ''
                        }
                        Setting {
                            id: control
                            property var modelData: entry.modelData
                            glyph: ({
                                    qualityPreset: '◫',
                                    targetFps: '◴',
                                    graphicsApi: '◇',
                                    pauseOnFullscreen: '⛶',
                                    sceneAa: '◩',
                                    masterVolume: '♫',
                                    language: '◎',
                                    playlistShuffle: '⤨',
                                    highPerfGpu: '▣',
                                    startAtLogin: '◷',
                                    bloomEnabled: '☼',
                                    playlistIntervalMinutes: '◷'
                                })[key] || (box.pane === 'playback' ? '◫' : '◇')
                            pivot: ['qualityPreset', 'renderScalePercent', 'particleDensityPercent', 'shadowQuality', 'graphicsApi', 'sceneAa'].includes(key)
                            fps: key === 'targetFps'
                            hint: win.tr('settings.' + (modelData[4] || key) + 'Hint', key === 'playlistShuffle' ? win.local('Play each wallpaper once before repeating.', 'Каждые обои показываются один раз за круг.') : key === 'graphicsApi' ? win.local('Vulkan by default. Falls back to OpenGL.', 'По умолчанию Vulkan, резервный API — OpenGL.') : '').replace(/<[^>]+>/g, '')
                            property string key: modelData[0]
                            title: win.tr(key === 'startAtLogin' ? 'linux.settings.startAtLogin' : 'settings.' + (modelData[4] || key), modelData[1])
                            current: modelData[5] ? !win.effective[key] : win.effective[key]
                            // Nested lists exposed by a Repeater are Qt sequences, not always JS arrays.
                            values: modelData[2]?.length ? Array.from(modelData[2]) : []
                            names: key === 'shadowQuality' ? [win.local('Off', 'Выкл.'), win.tr('preset.medium', 'Medium'), win.tr('preset.high', 'High')] : key === 'qualityPreset' ? values.map(v => win.tr('preset.' + v, v)) : values.length ? (modelData[3] || values) : []
                            low: typeof modelData[2] === 'number' ? modelData[2] : 0
                            high: typeof modelData[3] === 'number' ? modelData[3] : 100
                            onEdited: v => win.edit(key, modelData[5] ? !v : v)
                        }
                    }
                }
                Column {
                    visible: box.pane === 'playback'
                    width: parent.width
                    spacing: 6
                    Caption {
                        heading: true
                        text: win.tr('settings.appRules', 'Application rules')
                    }
                    Repeater {
                        model: win.settings.appRules || []
                        RowLayout {
                            required property int index
                            required property var modelData
                            width: parent.width
                            Caption {
                                Layout.fillWidth: true
                                text: parent.modelData.exe_name + ' · ' + parent.modelData.action
                            }
                            ActionButton {
                                text: '−'
                                onClicked: win.cmd('saveAppRules', {
                                    rules: win.settings.appRules.filter((v, i) => i !== parent.index)
                                })
                            }
                        }
                    }
                    RowLayout {
                        width: parent.width
                        Field {
                            id: appName
                            Layout.fillWidth: true
                            placeholderText: 'firefox, vlc…'
                        }
                        Choice {
                            id: rule
                            values: ['pause', 'mute', 'keep_running']
                            names: [win.tr('settings.appRule.pause', 'Pause'), win.tr('settings.appRule.muteAudio', 'Mute'), win.tr('settings.appRule.keepRunning', 'Keep running')]
                        }
                        ActionButton {
                            text: win.tr('settings.addRule', 'Add rule')
                            enabled: appName.text.trim().length > 0
                            onClicked: {
                                win.cmd('saveAppRules', {
                                    rules: (win.settings.appRules || []).concat({
                                        exe_name: appName.text.trim(),
                                        action: rule.values[rule.currentIndex]
                                    })
                                });
                                appName.clear();
                            }
                        }
                    }
                }
                Column {
                    visible: box.pane === 'system'
                    width: parent.width
                    spacing: 8
                    Setting {
                        title: win.tr('settings.hideWePresets', 'Hide built-in projects')
                        current: !!win.settings.hideWePresets
                        onEdited: v => win.cmd('hideWePresets', {
                                hide: v
                            })
                    }
                    Flow {
                        width: parent.width
                        spacing: 6
                        ActionButton {
                            text: win.tr('settings.browse', 'Browse assets')
                            onClicked: win.cmd('browseFolder', {
                                target: 'weAssets'
                            })
                        }
                        ActionButton {
                            text: win.tr('settings.addFolder', 'Add folder')
                            onClicked: win.cmd('browseFolder', {
                                target: 'extraDir'
                            })
                        }
                        ActionButton {
                            text: win.tr('settings.restoreHidden', 'Restore hidden')
                            onClicked: win.cmd('restoreHiddenWallpapers')
                        }
                        ActionButton {
                            text: win.tr('settings.checkNow', 'Check now')
                            onClicked: win.cmd('checkForUpdates')
                        }
                        ActionButton {
                            text: win.tr('settings.openLogs', 'Open logs')
                            onClicked: win.cmd('openLogsFolder')
                        }
                        ActionButton {
                            text: win.tr('settings.runWizard', 'Initial setup')
                            onClicked: wizard.open()
                        }
                        ActionButton {
                            text: win.tr('settings.quitButton', 'Quit')
                            onClicked: win.cmd('quitApp')
                        }
                    }
                    Repeater {
                        model: win.effective.extraLibraryDirs || []
                        ActionButton {
                            required property string modelData
                            text: '−  ' + modelData
                            onClicked: win.edit('extraLibraryDirs', win.effective.extraLibraryDirs.filter(d => d !== modelData))
                        }
                    }
                    Caption {
                        heading: true
                        text: win.tr('settings.shortcuts', 'Shortcuts')
                    }
                    Repeater {
                        model: win.settings.shortcuts || []
                        ActionButton {
                            required property var modelData
                            required property int index
                            text: '−  ' + modelData.keys + '   ' + (modelData.monitor || '') + ' ' + (modelData.playlistId || '')
                            onClicked: win.cmd('saveShortcuts', {
                                shortcuts: win.settings.shortcuts.filter((x, i) => i !== index)
                            })
                        }
                    }
                    RowLayout {
                        width: parent.width
                        Field {
                            id: hotkey
                            placeholderText: 'Ctrl+Alt+K'
                            Layout.fillWidth: true
                        }
                        Choice {
                            id: hotplaylist
                            values: [''].concat((win.settings.playlists || []).map(x => x.id))
                            names: [win.tr('displays.nextWallpaper', 'Next wallpaper')].concat((win.settings.playlists || []).map(x => x.name))
                        }
                        Choice {
                            id: hotmonitor
                            values: win.monitorKeys
                            names: win.monitorNames
                        }
                        ActionButton {
                            text: win.tr('common.add', 'Add')
                            enabled: hotkey.text.length > 0
                            onClicked: {
                                win.cmd('saveShortcuts', {
                                    shortcuts: (win.settings.shortcuts || []).concat({
                                        keys: hotkey.text,
                                        playlistId: hotplaylist.values[hotplaylist.currentIndex] || null,
                                        monitor: hotmonitor.currentIndex ? hotmonitor.values[hotmonitor.currentIndex] : null
                                    })
                                });
                                hotkey.clear();
                            }
                        }
                    }
                }
                Column {
                    visible: box.pane === 'playlists'
                    width: parent.width
                    spacing: 7
                    Repeater {
                        model: [win.settings.playlists || [], win.settings.libraryFolders || []]
                        Column {
                            id: groups
                            required property var modelData
                            required property int index
                            property bool folder: index === 1
                            width: parent.width
                            spacing: 6
                            Caption {
                                heading: true
                                text: groups.folder ? win.local('Folders', 'Папки') : win.tr('settings.playlists', 'Playlists')
                            }
                            Repeater {
                                model: groups.modelData
                                RowLayout {
                                    id: g
                                    required property var modelData
                                    required property int index
                                    width: parent.width
                                    Caption {
                                        text: g.modelData.name + '   ·   ' + g.modelData.items.length
                                        Layout.fillWidth: true
                                    }
                                    ActionButton {
                                        visible: !groups.folder
                                        text: win.tr('settings.playlists.use', 'Use')
                                        selected: win.settings.activePlaylistId === g.modelData.id
                                        onClicked: box.saveGroups(false, groups.modelData, selected ? '' : g.modelData.id)
                                    }
                                    ActionButton {
                                        text: win.tr('common.remove', 'Remove')
                                        onClicked: removeDialog.ask(groups.folder, g.modelData)
                                    }
                                }
                            }
                            RowLayout {
                                width: parent.width
                                Field {
                                    id: title
                                    Layout.fillWidth: true
                                    placeholderText: win.tr('settings.playlistPlaceholder', 'Name')
                                }
                                ActionButton {
                                    text: win.tr('common.add', 'Add')
                                    enabled: title.text.trim().length > 0
                                    onClicked: {
                                        box.saveGroups(groups.folder, groups.modelData.concat({
                                            id: 'qt-' + Date.now(),
                                            name: title.text.trim(),
                                            items: []
                                        }));
                                        title.clear();
                                    }
                                }
                            }
                        }
                    }
                    ActionButton {
                        text: win.tr('settings.nextWallpaperNow', 'Next wallpaper')
                        onClicked: win.cmd('nextWallpaper')
                    }
                }
            }
        }
        RowLayout {
            Caption {
                subtle: true
                text: 'FRustless-KDE  ·  ' + (win.snapshot.appVersion || '')
                Layout.fillWidth: true
            }
            ActionButton {
                text: win.tr('common.cancel', 'Cancel')
                onClicked: win.changes = {}
            }
            ActionButton {
                text: win.tr('settings.saveApply', 'Save & Apply')
                primary: true
                onClicked: win.save()
            }
        }
    }
    Dialog {
        id: removeDialog
        property var entry: ({})
        property bool folder: false
        function ask(isFolder, item) {
            folder = isFolder;
            entry = item;
            open();
        }
        title: win.tr('common.remove', 'Remove')
        parent: Overlay.overlay
        anchors.centerIn: parent
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        Label {
            textFormat: Text.PlainText
            text: removeDialog.entry.name || ''
        }
        onAccepted: box.saveGroups(folder, (folder ? win.settings.libraryFolders : win.settings.playlists).filter(g => g.id !== entry.id))
    }
}
