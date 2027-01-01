import QtQuick
import QtQuick.Controls.Basic

ComboBox {
    id: box
    property var values: []
    property var names: values
    property var chosen: null
    signal picked(var value)
    model: names
    currentIndex: Math.max(0, values.indexOf(chosen))
    onActivated: index => picked(values[index])
    implicitHeight: 32
    implicitWidth: 146
    leftPadding: 10
    rightPadding: 22
    contentItem: Caption {
        text: box.displayText
    }
    indicator: Caption {
        x: box.width - 20
        anchors.verticalCenter: parent.verticalCenter
        text: '⌄'
    }
    background: Rectangle {
        color: box.hovered ? '#1fffffff' : '#0effffff'
        radius: 6
        border.color: box.visualFocus ? win.accent : '#19ffffff'
    }
    delegate: ItemDelegate {
        required property int index
        width: box.width
        height: 31
        background: Rectangle {
            color: parent.hovered || index === box.currentIndex ? '#404657' : '#242737'
        }
        contentItem: Caption {
            text: String(box.names[index] ?? '')
        }
    }
    popup: Popup {
        y: box.height + 2
        width: box.width
        implicitHeight: Math.min(312, contentItem.implicitHeight + 8)
        padding: 4
        contentItem: ListView {
            clip: true
            implicitHeight: contentHeight
            model: box.popup.visible ? box.delegateModel : null
            currentIndex: box.currentIndex
            ScrollBar.vertical: ScrollBar {}
        }
        background: Rectangle {
            color: '#242737'
            border.color: '#4fffffff'
            radius: 7
        }
    }
}
