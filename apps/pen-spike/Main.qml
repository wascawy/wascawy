// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import PenSpike

ApplicationWindow {
    width: 1280
    height: 860
    visible: true
    title: "Wascawy: pen input test"

    // The canvas is always white, so keep controls light even in dark mode.
    palette.window: "white"
    palette.windowText: "black"
    palette.text: "black"
    palette.button: "#f0f0f0"
    palette.buttonText: "black"

    PenCanvas {
        id: canvas
        anchors.fill: parent
        overlay: panelBox

        // Third measurement path: what a QML pointer handler sees. It only
        // takes a passive grab, so the canvas still gets the events.
        PointHandler {
            id: handler
            onPointChanged: if (active) canvas.noteQmlSample(handler.point.pressure, handler.point.device ? handler.point.device.type : -1)
        }
    }

    Rectangle {
        id: panelBox
        anchors { left: parent.left; top: parent.top; margins: 12 }
        width: panel.implicitWidth + 24
        height: panel.implicitHeight + 24
        radius: 8
        color: "#e6ffffff"
        border.color: "#c0c0c0"

        Column {
            id: panel
            anchors.centerIn: parent
            spacing: 8

            Text {
                text: canvas.stats
                font.family: "Menlo"
                font.pixelSize: 12
            }

            Row {
                spacing: 8
                Button { text: "Clear"; onClicked: canvas.clear() }
                Label { text: "Size"; anchors.verticalCenter: parent.verticalCenter }
                Slider {
                    from: 2; to: 128; value: canvas.brushSize
                    onMoved: canvas.brushSize = value
                }
                Label {
                    text: Math.round(canvas.brushSize)
                    anchors.verticalCenter: parent.verticalCenter
                }
            }

            Row {
                spacing: 8
                Label { text: "Smoothing"; anchors.verticalCenter: parent.verticalCenter }
                Slider {
                    from: 0; to: 8; stepSize: 1; snapMode: Slider.SnapAlways
                    value: canvas.smoothing
                    onMoved: canvas.smoothing = value
                }
                Label {
                    text: canvas.smoothing
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }
    }
}
