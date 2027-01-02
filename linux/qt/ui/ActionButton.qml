import QtQuick
import QtQuick.Controls.Basic

Button {
    id: control
    property bool primary: false
    property bool selected: false
    property string tip: ''
    property color accentColor: win.accent
    leftPadding: 10
    rightPadding: 10
    implicitHeight: 32
    opacity: enabled ? 1 : 0.48
    hoverEnabled: true
    background: Rectangle {
        radius: 7
        border.width: 1
        border.color: control.visualFocus ? control.accentColor : (control.hovered ? '#48ffffff' : '#15ffffff')
        color: control.primary ? control.accentColor : (control.down ? '#38ffffff' : control.hovered || control.selected ? '#20ffffff' : '#0cffffff')
        Behavior on color {
            ColorAnimation {
                duration: 110
            }
        }
    }
    contentItem: Text {
        text: control.text
        textFormat: Text.PlainText
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        font.pixelSize: 13
        font.weight: control.primary || control.selected ? Font.DemiBold : Font.Medium
        color: control.primary ? '#10141c' : control.selected ? 'white' : '#e2e5ef'
        elide: Text.ElideRight
    }
    ToolTip.text: tip || text
    ToolTip.delay: 550
    ToolTip.visible: hovered && (tip.length > 0 || !!contentItem.truncated)
}
