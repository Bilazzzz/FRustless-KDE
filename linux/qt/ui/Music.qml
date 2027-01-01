import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Tile {
    id: box
    radius: 14
    color: '#b81b1d2b'
    property var draft: ({})
    property var music: Object.assign({}, win.settings.music || {}, draft)
    RowLayout {
        anchors.fill: parent
        anchors.margins: 22
        spacing: 22
        ColumnLayout {
            Layout.preferredWidth: Math.min(420, box.width * 0.41)
            spacing: 10
            Tile {
                Layout.fillWidth: true
                Layout.preferredHeight: width * 0.65
                clip: true
                Image {
                    anchors.fill: parent
                    source: win.preview(win.entries.find(w => w.path === box.music.backgroundPath)?.previewUrl)
                    fillMode: Image.PreserveAspectCrop
                    opacity: 0.7
                }
                Caption {
                    anchors.centerIn: parent
                    heading: true
                    text: '♫   ' + win.tr('music.previewNowPlaying', 'Now playing · {source}').replace('{source}', box.music.sourceFilter === 'spotify' ? 'Spotify' : box.music.sourceFilter === 'apple_music' ? 'Apple Music' : 'MPRIS')
                }
                Row {
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: 16
                    spacing: 4
                    height: 40
                    visible: !!box.music.visualizerEnabled
                    Repeater {
                        model: 31
                        Rectangle {
                            required property int index
                            anchors.bottom: parent.bottom
                            color: win.accent
                            width: 5
                            radius: 2
                            height: 8 + 26 * Math.abs(Math.sin(index * 0.55))
                        }
                    }
                }
            }
            Caption {
                heading: true
                text: win.tr('music.title', 'Music')
            }
            Caption {
                subtle: true
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: win.tr('linux.music.subtitle', 'Show your current MPRIS track on the desktop')
            }
            Choice {
                values: win.monitorKeys
                names: win.monitorNames
                chosen: win.monitor
                onPicked: v => win.monitor = v
                Layout.fillWidth: true
            }
            ActionButton {
                Layout.fillWidth: true
                primary: true
                text: win.tr('music.apply', 'Apply')
                onClicked: win.cmd('applyMusicWallpaper', {
                    monitorKey: win.monitor,
                    music: box.music
                })
            }
            ActionButton {
                Layout.fillWidth: true
                text: win.tr('music.stop', 'Stop')
                enabled: !!win.status.musicActive
                onClicked: win.cmd('stopMusicWallpaper')
            }
        }
        ScrollView {
            id: sc
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            contentWidth: availableWidth
            Column {
                width: sc.availableWidth - 12
                spacing: 6
                Repeater {
                    model: [['sourceFilter', 'sourceLabel', 'Source', ['all', 'spotify', 'apple_music']], ['excludeBrowsers', 'excludeBrowsersLabel', 'Exclude browsers'], ['visualizerEnabled', 'vizToggleLabel', 'Visualizer'], ['visualizerStyle', 'vizStyleLabel', 'Style', ['bars', 'mirror', 'wave']], ['backdropStyle', 'backdropLabel', 'Backdrop', ['blur', 'gradient', 'minimal']], ['backgroundBlur', 'backgroundBlur', 'Blur'], ['backgroundBrightness', 'backgroundBrightness', 'Brightness'], ['backgroundOpacity', 'backgroundOpacity', 'Opacity'], ['showAlbumArt', 'showArtLabel', 'Cover'], ['showTrackInfo', 'showInfoLabel', 'Track info'], ['showProgress', 'showProgressLabel', 'Progress']]
                    Setting {
                        required property var modelData
                        property string key: modelData[0]
                        title: win.tr('music.' + modelData[1], modelData[2])
                        current: box.music[key]
                        values: modelData[3] || []
                        names: key === 'sourceFilter' ? [win.tr('music.sourceAll', 'Any App'), 'Spotify', 'Apple Music'] : values.map(v => win.tr((key === 'visualizerStyle' ? 'music.viz' : 'music.backdrop') + v[0].toUpperCase() + v.slice(1), v))
                        onEdited: v => box.draft = Object.assign({}, box.draft, {
                                [key]: v
                            })
                    }
                }
                ActionButton {
                    text: win.tr('music.browseBackground', 'Browse background')
                    onClicked: {
                        win.cmd('pickMusicBackground', {
                            music: box.music
                        });
                        box.draft = {};
                    }
                }
                Choice {
                    width: parent.width
                    property var candidates: win.entries.filter(w => w.musicBackgroundFile)
                    values: [''].concat(candidates.map(w => w.musicBackgroundFile))
                    names: [win.tr('music.builtInBackground', 'Built in')].concat(candidates.map(w => w.title))
                    chosen: box.music.backgroundPath || ''
                    onPicked: v => box.draft = Object.assign({}, box.draft, {
                            backgroundPath: v || null
                        })
                }
                ActionButton {
                    text: win.tr('settings.saveApply', 'Save & Apply')
                    onClicked: {
                        win.cmd('saveMusicSettings', {
                            music: box.music,
                            applyIfActive: true
                        });
                        box.draft = {};
                    }
                }
            }
        }
    }
}
