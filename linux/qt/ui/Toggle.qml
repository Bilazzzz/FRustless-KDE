import QtQuick
import QtQuick.Controls.Basic

Switch {
    id: sw
    implicitWidth: 44
    implicitHeight: 26
    padding: 0
    contentItem: Item {}
    indicator: Rectangle {
        width: 42
        height: 21
        radius: 11
        anchors.centerIn: parent
        color: sw.checked ? win.accent : '#17202c'
        border.color: sw.checked ? win.accent : '#93a0af'
        Rectangle {
            width: 13
            height: 13
            radius: 7
            y: 4
            x: sw.checked ? 25 : 4
            color: sw.checked ? '#141720' : '#d3d6e0'
            Behavior on x {
                NumberAnimation {
                    duration: 115
                }
            }
        }
    }
}
