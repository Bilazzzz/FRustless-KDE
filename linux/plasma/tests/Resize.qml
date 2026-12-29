// SPDX-License-Identifier: GPL-3.0-only
import QtQuick
import "ui"

// input.sh sets QT_SCALE_FACTOR=1.5. Only resize the nested wallpaper host.
Window {
    id: host
    property int step: 0
    width: step === 1 ? 960 : 1280
    height: step === 1 ? 540 : 720
    flags: Qt.FramelessWindowHint
    visible: true
    Display { id: scene; anchors.fill: parent }
    Timer {
        id: sample
        interval: 350
        repeat: true
        running: true
        onTriggered: {
            const surface = scene.children[0].surface
            if (!surface || !surface.hasContent || surface.bufferSize.width !== host.width * 1.5
                    || surface.bufferSize.height !== host.height * 1.5) return
            stop()
            scene.grabToImage(result => {
                if (!result.saveToFile(Qt.application.arguments[2] + host.step + ".png")) return
                if (++host.step < 3) sample.start()
            })
        }
    }
}
