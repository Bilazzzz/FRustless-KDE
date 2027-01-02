import QtQuick

Rectangle {
    id: screen
    required property var music
    readonly property real unit: width / 100
    readonly property bool art: music.showAlbumArt !== false
    readonly property bool minimal: music.backdropStyle === 'minimal'
    radius: 9
    clip: true
    gradient: Gradient {
        orientation: Gradient.Horizontal
        GradientStop {
            position: 0
            color: screen.minimal ? '#0c0e13' : '#24344f'
        }
        GradientStop {
            position: .55
            color: screen.minimal ? '#0c0e13' : screen.music.backdropStyle === 'blur' ? '#334664' : '#2b2942'
        }
        GradientStop {
            position: 1
            color: screen.minimal ? '#0c0e13' : '#16202b'
        }
    }
    Rectangle {
        anchors.fill: parent
        radius: parent.radius
        color: 'black'
        opacity: Math.max(0, 1 - (screen.music.backgroundBrightness ?? 60) / 100 * (screen.music.backgroundOpacity ?? 100) / 100)
    }
    Rectangle {
        visible: screen.art
        x: parent.width * .177
        y: parent.height * .22
        width: parent.width * .192
        height: width
        radius: screen.unit * 1.4
        color: '#222a3a'
        border.color: '#30ffffff'
        Caption {
            anchors.centerIn: parent
            text: '♫'
            font.pixelSize: parent.width * .36
            opacity: .64
        }
    }
    Column {
        x: screen.width * (screen.art ? .396 : .177)
        width: screen.width * .837 - x
        y: screen.height * .24
        spacing: 1.2 * screen.unit
        Caption {
            width: parent.width
            font.pixelSize: 1.66 * screen.unit
            subtle: true
            text: win.tr('music.previewNowPlaying', 'NOW PLAYING · {source}').replace('{source}', screen.music.sourceFilter && screen.music.sourceFilter !== 'all' ? screen.music.sourceFilter : win.tr('music.sourceAll', 'Any player'))
        }
        Caption {
            visible: screen.music.showTrackInfo !== false
            font.pixelSize: screen.unit * 3.6
            font.bold: true
            text: win.tr('music.previewTrackTitle', 'Song title')
        }
        Caption {
            visible: screen.music.showTrackInfo !== false
            font.pixelSize: screen.unit * 1.95
            subtle: true
            text: win.tr('music.previewArtistName', 'Artist')
        }
        Rectangle {
            visible: screen.music.showProgress !== false
            width: parent.width
            height: Math.max(2, screen.unit * .46)
            radius: height / 2
            color: '#36ffffff'
            Rectangle {
                height: parent.height
                width: parent.width * .42
                radius: height / 2
                color: 'white'
            }
        }
        Caption {
            visible: screen.music.showControls !== false
            text: '◀◀     Ⅱ     ▶▶'
            font.pixelSize: screen.unit * 1.85
        }
    }
    Item {
        visible: screen.music.visualizerEnabled !== false
        x: parent.width * .18
        y: parent.height * .68
        width: parent.width * .65
        height: parent.height * .12
        Repeater {
            model: parent.visible ? 52 : 0
            Rectangle {
                required property int index
                readonly property bool wave: screen.music.visualizerStyle === 'wave'
                x: parent.width * index / 52
                width: parent.width / 78
                radius: width / 3
                y: wave ? parent.height * (.5 + Math.cos(index * .35) * .36) : screen.music.visualizerStyle === 'mirror' ? (parent.height - height) / 2 : parent.height - height
                height: wave ? width : parent.height * (.18 + Math.abs(Math.cos(index * .32) * Math.sin(index * .18)) * .77)
                color: '#d6e6ff'
            }
        }
    }
}
