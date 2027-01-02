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
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 12
            RowLayout {
                Layout.fillWidth: true
                Caption {
                    heading: true
                    Layout.fillWidth: true
                    text: win.tr('music.title', 'Music')
                }
                Caption {
                    visible: box.width > 1150
                    subtle: true
                    text: win.status.musicActive ? win.tr('music.active', 'Active') : win.tr('music.inactive', 'Not active')
                }
                ActionButton {
                    text: win.tr('music.stop', 'Stop')
                    visible: !!win.status.musicActive
                    onClicked: win.cmd('stopMusicWallpaper')
                }
                ActionButton {
                    primary: true
                    text: win.tr('music.apply', 'Apply')
                    onClicked: win.cmd('applyMusicWallpaper', {
                        monitorKey: win.monitor,
                        music: box.music
                    })
                }
            }
            Item {
                Layout.fillHeight: true
            }
            Caption {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
                text: win.tr('music.subtitle', 'Show your current MPRIS track on the desktop')
            }
            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 168
                Layout.preferredHeight: Math.min(width * 9 / 16, box.height * .68)
                MusicPreview {
                    anchors.centerIn: parent
                    width: Math.min(parent.width, parent.height * 16 / 9)
                    height: width * 9 / 16
                    music: box.music
                }
            }
            Caption {
                subtle: true
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
                text: win.tr('music.disclaimer', 'MPRIS • local playback')
            }
            Item {
                Layout.fillHeight: true
            }
        }
        ScrollView {
            id: sc
            Layout.preferredWidth: Math.min(455, box.width * .39)
            Layout.fillHeight: true
            clip: true
            contentWidth: availableWidth
            Column {
                width: sc.availableWidth - 12
                spacing: 6
                Caption {
                    heading: true
                    text: win.tr('nav.displays', 'Displays')
                }
                Choice {
                    width: parent.width
                    values: win.monitorKeys
                    names: win.monitorNames
                    chosen: win.monitor
                    onPicked: v => win.monitor = v
                }
                Repeater {
                    model: [['sourceFilter', 'sourceLabel', 'Source', ['all', 'spotify', 'apple_music']], ['excludeBrowsers', 'excludeBrowsersLabel', 'Exclude browsers'], ['visualizerEnabled', 'vizToggleLabel', 'Visualizer'], ['visualizerStyle', 'vizStyleLabel', 'Style', ['bars', 'mirror', 'wave']], ['backdropStyle', 'backdropLabel', 'Backdrop', ['blur', 'gradient', 'minimal']], ['backgroundBlur', 'backgroundBlur', 'Blur'], ['backgroundBrightness', 'backgroundBrightness', 'Brightness'], ['backgroundOpacity', 'backgroundOpacity', 'Opacity'], ['showAlbumArt', 'showArtLabel', 'Cover'], ['showTrackInfo', 'showInfoLabel', 'Track info'], ['showProgress', 'showProgressLabel', 'Progress'], ['showControls', 'showControlsLabel', 'Playback buttons']]
                    Setting {
                        required property var modelData
                        property string key: modelData[0]
                        title: win.tr('music.' + modelData[1], modelData[2])
                        hint: modelData[1].endsWith('Label') ? win.tr('music.' + modelData[1].replace(/Label$/, 'Hint'), '') : ''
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
                    width: parent.width
                    primary: true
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
