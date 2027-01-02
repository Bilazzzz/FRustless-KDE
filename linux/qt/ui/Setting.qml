import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Basic

Tile {
    id: row
    property string hint: ''
    property string glyph: ''
    property bool pivot: false
    property bool fps: false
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
    readonly property bool wide: width >= 815
    readonly property bool segmented: wide && pivot && values.length > 0
    function testPress(value) {
        for (let i = 0; i < segments.count; ++i) {
            const button = segments.itemAt(i);
            if (button?.visible && button.enabled && button.width > 0 && button.height > 0 && button.modelData === value) {
                button.clicked();
                return true;
            }
        }
        return false;
    }
    height: Math.max(row.glyph || row.hint ? 62 : 45, lead.implicitHeight + 18)
    color: rowHover.hovered ? '#14ffffff' : '#0bffffff'
    HoverHandler {
        id: rowHover
    }
    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        spacing: 14
        Caption {
            visible: !!row.glyph && row.width > 415
            text: row.glyph
            font.pixelSize: 19
            subtle: true
            Layout.preferredWidth: 22
            horizontalAlignment: Text.AlignHCenter
        }
        ColumnLayout {
            id: lead
            Layout.fillWidth: true
            spacing: 3
            Caption {
                text: row.title
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                font.pixelSize: 14
            }
            Caption {
                visible: !!row.hint && row.hint !== row.title
                text: row.hint
                subtle: true
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                font.pixelSize: 12
            }
        }
        Row {
            spacing: 3
            visible: row.segmented || (row.fps && row.wide)
            Repeater {
                id: segments
                model: row.fps ? [15, 24, 30, 60, 120] : row.pivot ? row.values : []
                ActionButton {
                    required property var modelData
                    required property int index
                    font.pixelSize: 12
                    text: row.fps ? String(modelData) : String(row.names[index] ?? modelData)
                    selected: modelData === row.current
                    enabled: modelData !== 'custom'
                    onClicked: row.edited(modelData)
                }
            }
        }
        Loader {
            visible: !row.segmented
            active: visible
            Layout.preferredWidth: row.fps && row.wide ? 64 : row.kind === 'bool' ? 44 : Math.min(270, row.width * 0.54)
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
                visible: !(row.fps && row.wide)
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
