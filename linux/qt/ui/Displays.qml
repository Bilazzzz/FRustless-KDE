import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Basic

Tile {
    id: panel
    radius: 14
    color: '#bc191c2b'
    property real originX: Math.min(0, ...win.monitors.map(m => m.x))
    property real originY: Math.min(0, ...win.monitors.map(m => m.y))
    property real span: Math.max(1, ...win.monitors.map(m => m.x + m.mapWidth)) - originX
    property real rise: Math.max(1, ...win.monitors.map(m => m.y + m.mapHeight)) - originY
    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 18
        spacing: 12
        RowLayout {
            Caption {
                heading: true
                text: win.tr('displays.title', 'Displays')
                Layout.fillWidth: true
            }
            Repeater {
                model: ['per_monitor', 'clone']
                ActionButton {
                    required property int index
                    required property string modelData
                    text: win.tr('displays.' + ['perDisplay', 'clone'][index], ['Per Display', 'Clone'][index])
                    selected: modelData === win.settings.displayMode
                    onClicked: win.cmd('setDisplayMode', {
                        mode: modelData
                    })
                }
            }
            ActionButton {
                text: win.tr('displays.arrange', 'Arrange')
                onClicked: win.cmd('openDisplaySettings')
            }
        }
        Item {
            id: map
            Layout.fillWidth: true
            Layout.fillHeight: true
            property real ratio: Math.min(width / panel.span, height / panel.rise) * 0.92
            Repeater {
                model: win.monitors
                Rectangle {
                    id: screenBox
                    required property var modelData
                    property var mon: modelData
                    x: (map.width - panel.span * map.ratio) / 2 + (mon.x - panel.originX) * map.ratio
                    y: (map.height - panel.rise * map.ratio) / 2 + (mon.y - panel.originY) * map.ratio
                    width: mon.mapWidth * map.ratio - 3
                    height: mon.mapHeight * map.ratio - 3
                    clip: true
                    color: '#333f54'
                    radius: 12
                    Image {
                        anchors.fill: parent
                        anchors.margins: 3
                        source: win.preview(win.entries.find(e => e.path === (screenBox.mon.assignedPath || win.status.activePath))?.previewThumbUrl)
                        asynchronous: true
                        fillMode: Image.PreserveAspectCrop
                        opacity: 0.5
                    }
                    Caption {
                        anchors.centerIn: parent
                        heading: true
                        horizontalAlignment: Text.AlignHCenter
                        text: screenBox.mon.label + '\n' + screenBox.mon.width + ' × ' + screenBox.mon.height + ' · ' + screenBox.mon.dpiPercent + '%'
                    }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: {
                            win.monitor = screenBox.mon.deviceName;
                            win.page = 'installed';
                        }
                    }
                }
            }
        }
        Repeater {
            model: win.monitors
            RowLayout {
                id: m
                required property var modelData
                property string device: modelData.deviceName
                Layout.fillWidth: true
                Caption {
                    text: m.device
                    Layout.fillWidth: true
                }
                Choice {
                    values: [''].concat((win.settings.playlists || []).map(p => p.id))
                    names: [win.tr('displays.playlistInherit', 'Inherit')].concat((win.settings.playlists || []).map(p => p.name))
                    chosen: win.settings.monitorPlaylists?.[m.device]?.playlistId || ''
                    onPicked: v => win.cmd('setMonitorPlaylist', {
                            monitorKey: m.device,
                            playlistId: v || null
                        })
                }
                ActionButton {
                    text: win.tr('displays.nextWallpaper', 'Next wallpaper')
                    onClicked: win.cmd('nextWallpaperForMonitor', {
                        monitorKey: m.device
                    })
                }
            }
        }
        Setting {
            title: win.tr('settings.defaultDisplay', 'Default display')
            values: win.monitorKeys
            names: win.monitorNames
            current: win.settings.defaultMonitor
            Layout.fillWidth: true
            onEdited: v => win.cmd('setDefaultMonitor', {
                    monitor_key: v
                })
        }
    }
}
