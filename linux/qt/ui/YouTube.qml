import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Tile {
    id: box
    color: '#bc16192a'
    radius: 14
    readonly property var video: win.youtube.preview || ({})
    readonly property bool checking: win.tools.ytdlpInstalled === undefined
    readonly property bool installed: !!win.tools.ytdlpInstalled
    readonly property string version: win.tools.ytdlpVersion ? ' · ' + win.tools.ytdlpVersion : ''
    readonly property bool busy: !!win.progress.stage
    readonly property bool canStart: installed && !busy && !!link.text.trim()
    readonly property bool canSave: canStart && !video.isLive
    function test(action) {
        link.text = 'https://youtu.be/00000000000';
        if (action === 'live' || action === 'file')
            start(false);
    }
    function prose(id) {
        return win.tr('yt.' + id, '').replace(/<[^>]*>/g, '').replace(/&gt;/g, '>').replace(/&amp;/g, '&');
    }
    function duration(t) {
        if (!t)
            return '';
        return (t >= 3600 ? Math.floor(t / 3600) + ':' : '') + String(Math.floor(t / 60) % 60).padStart(2, '0') + ':' + String(t % 60).padStart(2, '0');
    }
    function start(stream) {
        if (stream ? !canStart || !win.tools.libmpvAvailable : !canSave)
            return;
        win.cmd(stream ? 'addYouTubeStream' : 'downloadYouTubeWallpaper', {
            url: link.text.trim(),
            quality: quality.values[quality.currentIndex],
            include_audio: audio.checked,
            apply: play.checked
        });
    }
    ScrollView {
        id: sc
        anchors.fill: parent
        anchors.margins: 20
        clip: true
        contentWidth: availableWidth
        ColumnLayout {
            width: Math.min(960, sc.availableWidth - 20)
            x: (sc.availableWidth - width) / 2
            spacing: 14
            RowLayout {
                Layout.fillWidth: true
                ColumnLayout {
                    Layout.fillWidth: true
                    Caption {
                        heading: true
                        text: win.tr('yt.title', 'YouTube')
                        font.pixelSize: 22
                    }
                    Caption {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        subtle: true
                        text: box.prose('subtitle')
                    }
                }
                ActionButton {
                    text: win.tr('yt.recheckTools', 'Check yt-dlp')
                    onClicked: win.cmd('checkYtdlp')
                }
            }
            Tile {
                Layout.fillWidth: true
                Layout.preferredHeight: toolInfo.implicitHeight + 28
                color: box.checking ? '#0cffffff' : !box.installed || win.tools.ytdlpOutdated ? '#22ffc75f' : '#1547dc92'
                ColumnLayout {
                    id: toolInfo
                    anchors.fill: parent
                    anchors.margins: 14
                    Caption {
                        Layout.fillWidth: true
                        text: box.prose(box.checking ? 'checkingTools' : !box.installed ? 'toolMissingTitle' : win.tools.ytdlpOutdated ? 'toolOutdatedTitle' : 'toolDetected').replace('{version}', box.version)
                        font.weight: Font.DemiBold
                    }
                    Caption {
                        subtle: true
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: box.checking ? box.prose('checkingToolsDetail') : !box.installed ? box.prose('toolMissingDetail') : [box.prose(win.tools.ffmpegInstalled ? 'ffmpegFound' : 'ffmpegMissing'), box.prose(win.tools.libmpvAvailable ? 'streamReady' : 'libmpvMissing')].join('  ')
                    }
                }
            }
            Tile {
                Layout.fillWidth: true
                Layout.preferredHeight: form.implicitHeight + 32
                ColumnLayout {
                    id: form
                    anchors.fill: parent
                    anchors.margins: 16
                    spacing: 10
                    Caption {
                        text: box.prose('urlLabel')
                        font.weight: Font.DemiBold
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        Field {
                            id: link
                            placeholderText: box.prose('urlPlaceholder')
                            Layout.fillWidth: true
                            onTextEdited: win.youtube = {}
                            onAccepted: if (box.canStart)
                                probe.clicked()
                        }
                        ActionButton {
                            id: probe
                            text: box.prose('fetchPreview')
                            enabled: box.canStart
                            onClicked: win.cmd('probeYouTubeUrl', {
                                url: link.text.trim()
                            })
                        }
                    }
                    Caption {
                        text: win.youtube.error || ''
                        visible: !!text
                        color: '#ffb7b4'
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                    }
                }
            }
            Tile {
                visible: !!link.text.trim() || !!box.video.title || box.busy
                Layout.fillWidth: true
                Layout.preferredHeight: options.implicitHeight + 32
                ColumnLayout {
                    id: options
                    anchors.fill: parent
                    anchors.margins: 16
                    spacing: 14
                    RowLayout {
                        Layout.fillWidth: true
                        visible: !!box.video.title
                        spacing: 14
                        Image {
                            source: win.remote(box.video.thumbnailUrl)
                            asynchronous: true
                            sourceSize.width: 432
                            Layout.preferredHeight: 115
                            Layout.preferredWidth: 204
                            fillMode: Image.PreserveAspectFit
                            visible: !!source.toString()
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            Caption {
                                text: box.video.title || ''
                                heading: true
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                maximumLineCount: 3
                            }
                            Caption {
                                Layout.fillWidth: true
                                text: [box.video.channel, box.duration(box.video.durationSecs), box.video.maxHeight ? box.video.maxHeight + 'p' : '', box.video.isLive ? box.prose('live') : '', box.video.hasExisting ? box.prose('alreadyImported') : ''].filter(Boolean).join('  ·  ')
                                subtle: true
                            }
                            Caption {
                                Layout.fillWidth: true
                                visible: !!text
                                color: win.accent
                                wrapMode: Text.Wrap
                                text: box.video.isLive ? box.prose('liveNote') : box.video.durationSecs > 3600 ? box.prose('longNote') : ''
                            }
                        }
                    }
                    RowLayout {
                        spacing: 10
                        Caption {
                            text: box.prose('quality')
                        }
                        Choice {
                            id: quality
                            values: ['720p', '1080p', '1440p', '4K']
                            names: ['720p (HD)', '1080p (Full HD)', '1440p (2K)', '4K (2160p)']
                            chosen: '1080p'
                        }
                        Toggle {
                            id: audio
                            Accessible.name: box.prose('includeAudio')
                        }
                        Caption {
                            text: box.prose('includeAudio')
                        }
                        Toggle {
                            id: play
                            checked: true
                            Accessible.name: box.prose('applyImmediately')
                        }
                        Caption {
                            text: box.prose('applyImmediately')
                        }
                    }
                    Caption {
                        text: box.prose('audioNote')
                        visible: audio.checked && !win.tools.ffmpegInstalled
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        subtle: true
                    }
                    RowLayout {
                        ActionButton {
                            text: box.prose('streamZeroDisk')
                            enabled: box.canStart && !!win.tools.libmpvAvailable
                            onClicked: box.start(true)
                        }
                        ActionButton {
                            primary: true
                            text: box.prose(play.checked ? 'downloadApply' : 'downloadSave')
                            enabled: box.canSave
                            onClicked: box.start(false)
                        }
                        ActionButton {
                            text: box.prose('cancel')
                            visible: box.busy
                            onClicked: win.cmd('cancelYouTubeTask')
                        }
                    }
                    ProgressBar {
                        Layout.fillWidth: true
                        from: 0
                        to: 100
                        value: win.progress.percent || 0
                        visible: box.busy
                    }
                    Caption {
                        visible: box.busy
                        text: [win.progress.stage, win.progress.speed, win.progress.message].filter(Boolean).join(' · ')
                        Layout.fillWidth: true
                        subtle: true
                    }
                }
            }
            Caption {
                Layout.fillWidth: true
                text: box.prose('disclaimer')
                subtle: true
                wrapMode: Text.Wrap
            }
        }
    }
}
