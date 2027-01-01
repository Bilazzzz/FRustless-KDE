import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Tile {
    id: box
    color: '#bc16192a'
    radius: 14
    property var video: win.youtube.preview || ({})
    function start(stream) {
        win.cmd(stream ? 'addYouTubeStream' : 'downloadYouTubeWallpaper', {
            url: link.text.trim(),
            quality: quality.values[quality.currentIndex],
            include_audio: audio.checked,
            apply: play.checked
        });
    }
    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(780, parent.width - 50)
        spacing: 12
        RowLayout {
            Caption {
                heading: true
                text: win.tr('yt.title', 'YouTube')
                Layout.fillWidth: true
            }
            ActionButton {
                text: win.tr('yt.recheckTools', 'Check yt-dlp')
                onClicked: win.cmd('checkYtdlp')
            }
        }
        Caption {
            text: win.tools.error || win.tools.version || ''
            Layout.fillWidth: true
            subtle: true
        }
        RowLayout {
            Field {
                id: link
                placeholderText: 'https://www.youtube.com/watch?v=…'
                Layout.fillWidth: true
                onAccepted: win.cmd('probeYouTubeUrl', {
                    url: text.trim()
                })
            }
            ActionButton {
                text: win.tr('yt.fetchPreview', 'Preview')
                enabled: !!link.text.trim()
                onClicked: win.cmd('probeYouTubeUrl', {
                    url: link.text.trim()
                })
            }
        }
        Image {
            source: win.remote(box.video.thumbnailUrl)
            asynchronous: true
            Layout.preferredHeight: 180
            Layout.fillWidth: true
            fillMode: Image.PreserveAspectFit
            visible: !!source.toString()
        }
        Caption {
            text: box.video.title || win.youtube.error || ''
            Layout.fillWidth: true
        }
        RowLayout {
            Caption {
                text: win.tr('yt.quality', 'Quality')
            }
            Choice {
                id: quality
                values: ['480p', '720p', '1080p', '1440p', '2160p', 'best']
                chosen: '1080p'
            }
            Toggle {
                id: audio
                checked: true
            }
            Caption {
                text: win.tr('inspector.wallpaperAudio', 'Audio')
            }
            Toggle {
                id: play
                checked: true
            }
            Caption {
                text: win.tr('inspector.applyWallpaper', 'Apply')
            }
        }
        RowLayout {
            ActionButton {
                text: win.tr('yt.streamZeroDisk', 'Stream')
                enabled: !!link.text.trim()
                onClicked: box.start(true)
            }
            ActionButton {
                primary: true
                text: win.tr('yt.downloadSave', 'Download')
                enabled: !!link.text.trim()
                onClicked: box.start(false)
            }
            ActionButton {
                text: win.tr('common.cancel', 'Cancel')
                onClicked: win.cmd('cancelYouTubeTask')
            }
        }
        ProgressBar {
            Layout.fillWidth: true
            from: 0
            to: 100
            value: win.progress.percent || 0
            visible: !!win.progress.stage
        }
        Caption {
            text: [win.progress.stage, win.progress.speed, win.progress.message].filter(x => x).join(' · ')
            Layout.fillWidth: true
            subtle: true
        }
    }
}
