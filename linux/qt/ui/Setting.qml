import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Basic

Tile {
    id: row
    property string title
    property var current
    property var values: []
    property var names: values
    property real low: 0
    property real high: 100
    property real increment: 1
    property string kind: values.length ? 'choice' : typeof current === 'boolean' ? 'bool' : typeof current === 'number' ? 'number' : 'text'
    signal edited(var value)
    width: parent.width
    height: Math.max(45, cap.implicitHeight + 16)
    RowLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 8
        Caption {
            id: cap
            text: row.title
            Layout.fillWidth: true
            Layout.minimumWidth: 45
            wrapMode: Text.WordWrap
            maximumLineCount: 3
        }
        Loader {
            Layout.preferredWidth: row.kind === 'bool' ? 44 : Math.min(270, row.width * 0.54)
            sourceComponent: row.kind === 'choice' ? choice : row.kind === 'number' ? slider : row.kind === 'bool' ? toggle : row.kind === 'color' ? colorBox : editor
        }
    }
    Component {
        id: toggle
        Toggle {
            checked: Boolean(row.current)
            onClicked: row.edited(checked)
            Accessible.name: row.title
        }
    }
    Component {
        id: choice
        Choice {
            values: row.values
            names: row.names
            chosen: row.current
            onPicked: value => row.edited(value)
        }
    }
    Component {
        id: editor
        Field {
            text: String(row.current ?? '')
            onEditingFinished: row.edited(text)
        }
    }
    Component {
        id: colorBox
        ActionButton {
            property string hex: win.hexColor(row.current)
            text: hex
            Rectangle {
                x: 7
                y: 7
                width: 18
                height: 18
                radius: 4
                color: parent.hex
            }
            onClicked: {
                const c = bridge.color(hex);
                if (c !== hex)
                    row.edited([1, 3, 5].map(i => (parseInt(c.substr(i, 2), 16) / 255).toFixed(6)).join(' '));
            }
        }
    }
    Component {
        id: slider
        RowLayout {
            Slider {
                id: s
                Layout.fillWidth: true
                Layout.minimumWidth: 26
                from: row.low
                to: row.high
                stepSize: row.increment
                value: Number(row.current)
                palette.highlight: win.accent
                onMoved: row.edited(Number(value.toFixed(4)))
                Accessible.name: row.title
            }
            Field {
                Layout.preferredWidth: 55
                text: String(Number(s.value.toFixed(3)))
                horizontalAlignment: Text.AlignHCenter
                leftPadding: 2
                rightPadding: 2
                onEditingFinished: {
                    let n = Number(text);
                    if (isFinite(n))
                        row.edited(Math.min(row.high, Math.max(row.low, n)));
                    text = Qt.binding(() => String(Number(s.value.toFixed(3))));
                }
            }
        }
    }
}
