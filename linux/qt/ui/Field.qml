import QtQuick
import QtQuick.Controls.Basic

TextField {
    id: box
    implicitHeight: 32
    leftPadding: 10
    rightPadding: 10
    color: 'white'
    placeholderTextColor: '#b5bbcf'
    selectByMouse: true
    selectionColor: win.accent
    selectedTextColor: '#191e27'
    font.pixelSize: 13
    background: Rectangle {
        color: '#54060912'
        radius: 7
        border.color: box.activeFocus ? win.accent : '#1fffffff'
    }
}
