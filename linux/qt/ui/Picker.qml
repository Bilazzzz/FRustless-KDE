import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Popup {
    id: dialog
    parent: Overlay.overlay
    anchors.centerIn: parent
    modal: true
    width: Math.min(win.width - 80, 820)
    height: Math.min(win.height - 80, 620)
    padding: 22
    background: Rectangle {
        color: '#202433'
        radius: 16
        border.color: '#4cffffff'
    }
    property var ids: []
    onClosed: {
        ids = [];
        if (win.picker.state !== 'closed')
            win.cmd('picker', {
                action: {
                    op: 'close'
                }
            });
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 10
        Caption {
            heading: true
            text: win.tr('picker.dialogTitle', 'Browse folder')
        }
        Caption {
            Layout.fillWidth: true
            text: win.picker.message || win.picker.folder || String(win.picker.found || '')
            subtle: true
        }
        GridView {
            id: files
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: win.picker.items || []
            cellWidth: width / 3
            cellHeight: 156
            delegate: Item {
                required property var modelData
                width: files.cellWidth
                height: files.cellHeight
                Image {
                    anchors.fill: parent
                    anchors.margins: 8
                    source: win.preview(parent.modelData.thumb)
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                }
                ActionButton {
                    width: parent.width - 16
                    x: 8
                    y: 110
                    property var item: parent.modelData
                    text: (selected ? '✓ ' : '') + item.title
                    selected: dialog.ids.includes(item.id)
                    enabled: !item.inLibrary
                    onClicked: dialog.ids = selected ? dialog.ids.filter(id => id !== item.id) : dialog.ids.concat(item.id)
                    background: Rectangle {
                        radius: 6
                        color: parent.selected ? '#344e79' : '#dd0a101c'
                    }
                }
            }
        }
        RowLayout {
            ActionButton {
                text: win.tr('filter.all', 'All')
                onClicked: dialog.ids = win.picker.items.filter(w => !w.inLibrary).map(w => w.id)
                enabled: !!win.picker.items
            }
            ActionButton {
                text: win.tr('common.cancel', 'Cancel')
                onClicked: dialog.close()
            }
            ActionButton {
                text: win.tr('common.add', 'Add') + ' · ' + dialog.ids.length
                primary: true
                enabled: dialog.ids.length > 0
                onClicked: win.cmd('picker', {
                    action: {
                        op: 'add',
                        session: win.picker.session,
                        ids: dialog.ids
                    }
                })
            }
        }
    }
}
