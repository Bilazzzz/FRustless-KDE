// SPDX-License-Identifier: GPL-3.0-only
import QtQuick
import QtTest
import "ui"

Window {
    width: 1920
    height: 1080
    visibility: Window.FullScreen
    visible: true
    Display { id: scene; anchors.fill: parent }
    MouseArea {
        id: overlay
        anchors.fill: parent
        hoverEnabled: true
        onClicked: console.log("desktop click", mouseX, mouseY)
    }
    TestCase { id: test; when: false; name: "Input" }
    Timer {
        interval: 650
        repeat: true
        running: true
        onTriggered: {
            const view = scene.children[0]
            if (!view.surface || !view.surface.hasContent) return
            test.mouseMove(overlay, scene.width/3, scene.height/4)
            test.mousePress(overlay, scene.width/3, scene.height/4, Qt.LeftButton)
            test.mouseMove(overlay, scene.width/2, scene.height/2, 20, Qt.LeftButton)
            test.mouseRelease(overlay, scene.width/2, scene.height/2, Qt.LeftButton)
            scene.grabToImage(result => result.saveToFile(Qt.application.arguments[2]))
        }
    }
}
