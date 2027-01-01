import QtQuick

Text {
    property bool subtle: false
    property bool heading: false
    textFormat: Text.PlainText
    font.pixelSize: heading ? 16 : subtle ? 12 : 13
    font.weight: heading ? Font.DemiBold : Font.Normal
    color: subtle ? '#abb1c4' : '#edf0f9'
    elide: Text.ElideRight
    verticalAlignment: Text.AlignVCenter
}
