import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Basic

Tile {
    id: panel
    property var wp: win.current
    property var marked: []
    readonly property var markedKeys: new Set(marked)
    readonly property var memberKeys: markedKeys.has(wp.key) ? win.entries.filter(w => markedKeys.has(w.key)).map(w => w.normKey) : [wp.normKey]
    function containsSelection(items) {
        if (memberKeys.length === 1)
            return items.includes(memberKeys[0]);
        const members = new Set(items);
        return memberKeys.length > 0 && memberKeys.every(key => members.has(key));
    }
    function testCopy() {
        copyButton.clicked();
    }
    property alias menu: context
    property var props: ({})
    property var tone: ({})
    property var sound: ({})
    property string path: wp.path || ''
    property var playlists: win.settings.playlists || []
    property var folders: win.settings.libraryFolders || []
    signal apply
    color: '#b5191b2b'
    radius: 14
    onPathChanged: {
        props = {};
        tone = {};
        sound = {};
        scroll.contentItem.contentY = 0;
    }
    function action(cmd, data) {
        win.cmd(cmd, Object.assign({
            path: panel.path
        }, data || {}));
    }
    function save() {
        if (Object.keys(sound).length)
            action('saveWallpaperAudio', {
                muted: sound.audioMuted ?? wp.audioMuted,
                volume: sound.audioVolume ?? wp.audioVolume,
                apply_now: true
            });
        if (Object.keys(props).length)
            action('saveWallpaperProperties', {
                overrides: Object.assign({}, wp.overrides, props),
                apply_now: true
            });
        if (Object.keys(tone).length) {
            action('saveWallpaperDisplay', Object.assign({
                alignment: wp.alignment,
                playback_speed: wp.playbackSpeed,
                apply_now: true
            }, win.snake(tone)));
            if (tone.alignment && marked.length > 1)
                for (const other of win.entries)
                    if (markedKeys.has(other.key) && other.path !== path)
                        win.cmd('saveWallpaperDisplay', {
                            path: other.path,
                            alignment: tone.alignment,
                            playback_speed: other.playbackSpeed,
                            apply_now: true
                        });
        }
        props = {};
        tone = {};
        sound = {};
    }
    function membership(index, isFolder) {
        const list = (isFolder ? folders : playlists).slice();
        const group = list[index];
        const members = new Set(group.items);
        const keys = memberKeys;
        // Only remove a group when every member is already in this list.
        const remove = keys.every(key => members.has(key));
        for (const key of keys) {
            if (remove)
                members.delete(key);
            else
                members.add(key);
        }
        list[index] = Object.assign({}, group, {
            items: Array.from(members)
        });
        if (isFolder)
            win.cmd('saveFolders', {
                folders: list
            });
        else
            win.cmd('savePlaylists', {
                playlists: list,
                active_playlist_id: win.settings.activePlaylistId
            });
    }
    ScrollView {
        id: scroll
        anchors.fill: parent
        anchors.margins: 15
        clip: true
        contentWidth: availableWidth
        visible: !!panel.path
        Column {
            width: scroll.availableWidth
            spacing: 9
            Rectangle {
                width: parent.width
                height: width * 9 / 16
                color: '#30000000'
                radius: 9
                clip: true
                Image {
                    anchors.fill: parent
                    source: win.preview(panel.wp.previewIsAnimated ? panel.wp.previewThumbUrl : (panel.wp.previewUrl || panel.wp.previewThumbUrl))
                    asynchronous: true
                    fillMode: Image.PreserveAspectCrop
                }
                Loader {
                    anchors.fill: parent
                    active: !!panel.wp.previewIsAnimated && panel.visible && win.active
                    sourceComponent: Component {
                        AnimatedImage {
                            source: win.preview(panel.wp.previewUrl)
                            fillMode: Image.PreserveAspectCrop
                            asynchronous: true
                            cache: false
                        }
                    }
                }
                ActionButton {
                    anchors.right: parent.right
                    anchors.margins: 8
                    anchors.top: parent.top
                    text: panel.wp.isFavorite ? '★' : '☆'
                    onClicked: panel.action('toggleFavorite')
                }
            }
            Caption {
                heading: true
                width: parent.width
                text: panel.wp.title || ''
            }
            RowLayout {
                width: parent.width
                Caption {
                    Layout.fillWidth: true
                    text: [panel.wp.wallpaperType, panel.wp.audioReactive ? '♫' : ''].filter(Boolean).join('  ·  ')
                    subtle: true
                    font.pixelSize: 12
                }
                ActionButton {
                    id: copyButton
                    visible: !!panel.wp.id
                    Layout.maximumWidth: panel.width * .72
                    text: 'ID  ' + (panel.wp.id || '') + '  ⧉'
                    font.pixelSize: 12
                    ToolTip.visible: hovered
                    ToolTip.text: win.local('Copy ID · Ctrl+C', 'Копировать ID · Ctrl+C')
                    onClicked: win.copyId(panel.wp.id)
                }
            }
            Caption {
                width: parent.width
                text: library.details.summary(panel.wp)
                visible: !!text
                subtle: true
                font.pixelSize: 12
            }
            RowLayout {
                width: parent.width
                Caption {
                    text: win.tr('inspector.display', 'Display')
                }
                Choice {
                    Layout.fillWidth: true
                    values: win.monitorKeys
                    names: win.monitorNames
                    chosen: win.monitor
                    onPicked: v => win.monitor = v
                }
            }
            ActionButton {
                width: parent.width
                text: win.tr('inspector.applyWallpaper', 'Apply Wallpaper')
                primary: true
                enabled: !['Application', 'Unknown'].includes(panel.wp.wallpaperType)
                onClicked: {
                    panel.save();
                    panel.apply();
                }
            }
            RowLayout {
                width: parent.width
                ActionButton {
                    Layout.fillWidth: true
                    text: win.tr('inspector.stop', 'Stop')
                    enabled: !!win.status.workerCount
                    onClicked: win.cmd('stopWallpaper')
                }
                ActionButton {
                    text: '▱'
                    tip: win.tr('inspector.openFolderTitle', 'Open folder')
                    onClicked: panel.action('openFolder')
                }
                ActionButton {
                    text: '•••'
                    onClicked: context.popup()
                }
            }
            ActionButton {
                width: parent.width
                text: win.local('Try on desktop', 'Попробовать на рабочем столе')
                onClicked: panel.action('tryWallpaper', {
                    monitor_key: win.monitor,
                    title: panel.wp.title
                })
            }
            Caption {
                heading: true
                text: win.tr('inspector.properties', 'Properties')
            }
            Setting {
                title: win.tr('inspector.wallpaperAudio', 'Wallpaper audio')
                current: !(panel.sound.audioMuted ?? panel.wp.audioMuted)
                onEdited: v => panel.sound = Object.assign({}, panel.sound, {
                        audioMuted: !v
                    })
            }
            Setting {
                title: win.tr('inspector.volume', 'Volume')
                current: panel.sound.audioVolume ?? panel.wp.audioVolume ?? win.settings.masterVolume ?? 100
                onEdited: v => panel.sound = Object.assign({}, panel.sound, {
                        audioVolume: Math.round(v)
                    })
            }
            ActionButton {
                width: parent.width
                visible: !!panel.wp.canAddMusic
                text: panel.wp.musicName || win.tr('inspector.chooseMusic', 'Choose music')
                onClicked: panel.action(panel.wp.musicName ? 'clearWallpaperMusic' : 'pickWallpaperMusic')
            }
            Repeater {
                model: panel.wp.properties || []
                Loader {
                    id: field
                    required property var modelData
                    width: parent.width
                    sourceComponent: modelData.propType === 'text' ? label : propertyEditor
                    Component {
                        id: label
                        Caption {
                            width: field.width
                            heading: true
                            text: field.modelData.label
                        }
                    }
                    Component {
                        id: propertyEditor
                        Setting {
                            readonly property var spec: field.modelData
                            title: spec.label
                            current: panel.props[spec.key] ?? panel.wp.overrides?.[spec.key] ?? spec.defaultValue
                            values: (spec.options || []).map(x => x.value)
                            names: (spec.options || []).map(x => x.label)
                            low: spec.min ?? 0
                            high: spec.max ?? 100
                            increment: spec.step || 1
                            kind: ({
                                    slider: 'number',
                                    bool: 'bool',
                                    combo: 'choice',
                                    color: 'color'
                                })[spec.propType] || 'text'
                            onEdited: v => panel.props = Object.assign({}, panel.props, {
                                    [spec.key]: v
                                })
                        }
                    }
                }
            }
            Repeater {
                model: [['alignment', 'Alignment', ['cover', 'contain', 'stretch', 'center']], ['playbackSpeed', 'Playback speed', 0.25, 2, 0.05], ['zoom', 'Zoom', 1, 3, 0.01], ['positionX', 'Position X', 0, 1, 0.01], ['positionY', 'Position Y', 0, 1, 0.01], ['flipX', 'Flip horizontal'], ['flipY', 'Flip vertical'], ['saturation', 'Saturation', 0, 2, 0.01], ['hue', 'Hue', -180, 180, 1], ['brightness', 'Brightness', 0, 2, 0.01], ['contrast', 'Contrast', 0, 2, 0.01], ['gamma', 'Gamma', 0.25, 2.5, 0.01], ['stopAfter', 'Playback', [-1, 0, 5, 10, 30, 60]]]
                Setting {
                    required property var modelData
                    property string key: modelData[0]
                    title: win.tr('inspector.' + ({
                            flipX: 'flipHorizontal',
                            flipY: 'flipVertical',
                            stopAfter: 'playback'
                        }[key] || key), modelData[1])
                    current: panel.tone[key] ?? panel.wp[key]
                    values: Array.isArray(modelData[2]) ? modelData[2] : []
                    names: key === 'alignment' ? [win.tr('inspector.alignCover', 'Cover'), win.tr('inspector.alignContain', 'Contain'), win.tr('inspector.alignStretch', 'Stretch'), win.tr('inspector.alignCenter', 'Center')] : key === 'stopAfter' ? ['Loop', 'Once', '5 s', '10 s', '30 s', '60 s'] : values
                    low: typeof modelData[2] === 'number' ? modelData[2] : 0
                    high: modelData[3] ?? 1
                    increment: modelData[4] ?? 1
                    onEdited: v => panel.tone = Object.assign({}, panel.tone, {
                            [key]: v
                        })
                }
            }
            Repeater {
                model: [panel.playlists, panel.folders]
                Column {
                    required property int index
                    required property var modelData
                    property bool folder: index === 1
                    width: parent.width
                    spacing: 3
                    Caption {
                        visible: parent.modelData.length > 0
                        text: parent.folder ? win.local('Folders', 'Папки') : win.tr('settings.playlists', 'Playlists')
                    }
                    Repeater {
                        model: parent.modelData
                        ActionButton {
                            required property int index
                            required property var modelData
                            width: parent.width
                            text: (selected ? '✓  ' : '+  ') + modelData.name
                            selected: panel.containsSelection(modelData.items || [])
                            onClicked: panel.membership(index, parent.folder)
                        }
                    }
                }
            }
            ActionButton {
                width: parent.width
                primary: true
                text: win.tr('inspector.applyChanges', 'Apply changes')
                onClicked: panel.save()
            }
            ActionButton {
                width: parent.width
                text: win.tr('common.reset', 'Reset')
                onClicked: {
                    panel.props = {};
                    panel.action('resetWallpaperProperties', {
                        apply_now: true
                    });
                }
            }
        }
    }
    Caption {
        anchors.centerIn: parent
        visible: !panel.path
        text: win.tr('inspector.emptyTitle', 'Select a wallpaper')
    }
    Menu {
        id: context
        MenuItem {
            enabled: !!panel.wp.id
            text: win.local('Copy ID', 'Копировать ID') + '     Ctrl+C'
            onTriggered: win.copyId(panel.wp.id)
        }
        width: 250
        MenuItem {
            text: win.tr('inspector.openFolderTitle', 'Open folder')
            onTriggered: panel.action('openFolder')
        }
        MenuItem {
            text: 'Steam Workshop'
            enabled: /^\d+$/.test(panel.wp.id || '')
            onTriggered: win.cmd('openSteamWorkshop', {
                id: panel.wp.id
            })
        }
        MenuItem {
            text: win.local('Hide from library', 'Скрыть из библиотеки')
            onTriggered: panel.action('hideWallpaper')
        }
        MenuItem {
            text: win.local('Remove imported item', 'Убрать из импортированных')
            enabled: !!panel.wp.isImported
            onTriggered: panel.action('removeImported')
        }
        MenuItem {
            text: win.local('Delete from disk…', 'Удалить с диска…')
            enabled: !!panel.wp.isDeletable
            onTriggered: {
                confirm.item = panel.wp;
                confirm.open();
            }
        }
    }
    Dialog {
        id: confirm
        property var item: ({})
        parent: Overlay.overlay
        anchors.centerIn: parent
        modal: true
        title: win.local('Delete from disk?', 'Удалить с диска?')
        standardButtons: Dialog.Yes | Dialog.Cancel
        Label {
            textFormat: Text.PlainText
            text: confirm.item.title || ''
            width: 325
            wrapMode: Text.Wrap
        }
        onAccepted: if (item.isDeletable)
            win.cmd('deleteDownloadedWallpaper', {
                path: item.path
            })
    }
}
