import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Basic

Popup {
    id: wizardBox
    parent: Overlay.overlay
    anchors.centerIn: parent
    width: 540
    height: 498
    modal: true
    padding: 21
    closePolicy: Popup.NoAutoClose
    background: Rectangle {
        radius: 16
        color: '#ed1b1e30'
        border.color: '#3fffffff'
    }
    Overlay.modal: Rectangle {
        color: '#8c040715'
    }
    property int step: 0
    property var fields: ({})
    property string preset: 'high'
    function select(name) {
        preset = name;
        let f = Object.assign({}, fields, {
            qualityPreset: name
        });
        win.presetFields.forEach((key, i) => f[key] = win.presetValues[name][i]);
        fields = f;
    }
    onOpened: {
        step = 0;
        fields = {};
        select(win.presetValues[win.settings.qualityPreset] ? win.settings.qualityPreset : 'high');
        fields = Object.assign({}, fields, {
            targetFps: win.settings.targetFps || 30
        });
    }
    enter: Transition {
        NumberAnimation {
            property: 'opacity'
            from: 0
            to: 1
            duration: 180
        }
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 10
        Rectangle {
            Layout.fillWidth: true
            height: 2
            color: '#22ffffff'
            Rectangle {
                height: 2
                width: parent.width * (wizardBox.step + 1) / 3
                color: win.accent
                Behavior on width {
                    NumberAnimation {
                        duration: 180
                    }
                }
            }
        }
        RowLayout {
            Layout.preferredHeight: 69
            Image {
                source: 'qrc:/logo.png'
                sourceSize: Qt.size(32, 32)
                Layout.preferredHeight: 27
                Layout.preferredWidth: 27
            }
            ColumnLayout {
                Layout.fillWidth: true
                Caption {
                    heading: true
                    text: win.tr('ob.title', 'Initial Setup')
                }
                Caption {
                    Layout.fillWidth: true
                    wrapMode: Text.WordWrap
                    maximumLineCount: 2
                    subtle: true
                    text: win.tr('ob.subtitle', 'Configure performance and startup defaults')
                }
            }
            Repeater {
                model: ['quality', 'power', 'library']
                Caption {
                    required property int index
                    required property string modelData
                    subtle: index !== wizardBox.step
                    text: (index + 1) + ' ' + win.tr('ob.step.' + modelData, ['Quality', 'Power', 'Library'][index])
                }
            }
        }
        StackLayout {
            Layout.fillHeight: true
            currentIndex: wizardBox.step
            Column {
                spacing: 4
                Caption {
                    text: win.tr('ob.graphicsPreset', 'Graphics preset')
                }
                Repeater {
                    model: ['low', 'medium', 'high', 'ultra']
                    ActionButton {
                        required property string modelData
                        required property int index
                        width: parent.width
                        height: 54
                        selected: wizardBox.preset === modelData
                        onClicked: wizardBox.select(modelData)
                        contentItem: RowLayout {
                            Caption {
                                text: parent.parent.selected ? '◉' : '○'
                                color: win.accent
                            }
                            ColumnLayout {
                                Layout.fillWidth: true
                                Caption {
                                    text: win.tr('preset.' + modelData, ['Low', 'Medium', 'High', 'Ultra'][index])
                                }
                                Caption {
                                    Layout.fillWidth: true
                                    subtle: true
                                    text: win.tr('ob.preset.' + modelData + 'Desc', ['75% · 50% particles', '75% · 75% particles', '100% · bloom, shadows, reflections, SSAO', 'All effects, 60 FPS'][index])
                                }
                            }
                            Caption {
                                text: win.presetValues[modelData][0] + ' FPS'
                                subtle: true
                            }
                        }
                    }
                }
                Setting {
                    title: win.tr('ob.fpsLimit', 'Frame rate limit')
                    values: [15, 24, 30, 60, 90, 120, 144, 165, 240]
                    current: wizardBox.fields.targetFps
                    onEdited: v => wizardBox.fields = Object.assign({}, wizardBox.fields, {
                            targetFps: v
                        })
                }
            }
            Column {
                spacing: 5
                Repeater {
                    model: ['pauseOnFullscreen', 'pauseOnMaximized', 'pauseOnBatterySaver', 'closeToTray', 'startAtLogin']
                    Setting {
                        required property string modelData
                        required property int index
                        title: win.tr(['ob.pauseFullscreen', 'ob.pauseMaximized', 'ob.pauseBatterySaver', 'ob.closeToTray', 'linux.settings.startAtLogin'][index], ['Fullscreen', 'Maximized', 'Battery saver', 'Close to tray', 'Autostart'][index])
                        current: !!(wizardBox.fields[modelData] ?? win.settings[modelData])
                        onEdited: v => wizardBox.fields = Object.assign({}, wizardBox.fields, {
                                [modelData]: v
                            })
                    }
                }
            }
            Column {
                spacing: 14
                Caption {
                    text: win.tr('ob.installedWallpapers', 'Installed wallpapers') + '  ' + win.entries.length
                    heading: true
                }
                ActionButton {
                    text: win.tr('settings.addFolder', 'Add folder')
                    onClicked: win.cmd('browseFolder', {
                        target: 'extraDir'
                    })
                }
                ActionButton {
                    text: win.tr('settings.weImportButton', 'Import from Wallpaper Engine')
                    onClicked: win.cmd('importWallpaperEngine')
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            ActionButton {
                text: win.tr('ob.skip', 'Skip')
                onClicked: {
                    win.cmd('completeOnboarding');
                    wizardBox.close();
                }
            }
            Item {
                Layout.fillWidth: true
            }
            ActionButton {
                visible: wizardBox.step > 0
                text: win.tr('ob.back', 'Back')
                onClicked: wizardBox.step--
            }
            ActionButton {
                primary: true
                text: wizardBox.step === 2 ? win.tr('ob.finish', 'Finish') : win.tr('ob.next', 'Next')
                onClicked: {
                    if (wizardBox.step < 2)
                        wizardBox.step++;
                    else {
                        win.cmd('completeOnboarding', win.snake(wizardBox.fields));
                        wizardBox.close();
                    }
                }
            }
        }
    }
}
