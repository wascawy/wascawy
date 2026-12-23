// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import "theme.js" as T
import "icons.js" as Icons

// The tool strip: the menu button (off macOS), view tools, brush and
// eraser, colour picker, shapes and selection, undo and redo.
KPanel {
    id: strip
    required property var app
    required property var canvas
    // The menu opens beside this (see Main.qml, openMainMenu).
    readonly property Item menuButton: menuTool
    cornerSide: "none"

    component Sep: Item {
        width: 50
        height: 9
        Rectangle { anchors.centerIn: parent; width: parent.width; height: 1; color: T.divider }
    }
    component Tool: KButton {
        anchors.horizontalCenter: parent.horizontalCenter
        width: 46
        height: 42
        iconSize: 32
        iconLine: 1.5
    }

    Column {
        width: 50
        topPadding: 4
        bottomPadding: 6
        spacing: 0
        Tool {
            id: menuTool
            visible: app.useMenuButton
            icon: Icons.menu; tip: qsTr("Menu (F10)")
            onClicked: app.openMainMenu(menuTool)
        }
        Sep { visible: app.useMenuButton }
        Tool { icon: Icons.zoom; tip: qsTr("Zoom: drag up or down"); checked: canvas.mode === 1; onClicked: canvas.mode = 1 }
        Tool { icon: Icons.pan; tip: qsTr("Pan (or hold Space)"); checked: canvas.mode === 2; onClicked: canvas.mode = 2 }
        Tool { icon: Icons.rotate; tip: qsTr("Rotate the view"); checked: canvas.mode === 3; onClicked: canvas.mode = 3 }
        Sep {}
        Tool {
            icon: Icons.brush; tip: qsTr("Brush (B)")
            checked: canvas.mode === 0 && !app.erasing
            onClicked: { canvas.mode = 0; app.erasing = false }
        }
        Tool {
            icon: Icons.eraser; tip: qsTr("Eraser (E)")
            checked: canvas.mode === 0 && app.erasing
            onClicked: { canvas.mode = 0; app.erasing = true }
        }
        Tool { icon: Icons.eyedropper; tip: qsTr("Color picker (I)"); checked: canvas.mode === 7; onClicked: canvas.mode = 7 }
        Sep {}
        Tool { icon: Icons.shapes; tip: qsTr("Shapes (U)"); checked: canvas.mode === 8; onClicked: canvas.mode = 8 }
        // Which shape, while the shape tool is on.
        Column {
            visible: canvas.mode === 8
            anchors.horizontalCenter: parent.horizontalCenter
            Repeater {
                model: [
                    { icon: Icons.shapeLine, tip: qsTr("Line") },
                    { icon: Icons.shapeRect, tip: qsTr("Rectangle (Shift: square)") },
                    { icon: Icons.shapeEllipse, tip: qsTr("Ellipse from the center (Shift: circle)") },
                    { icon: Icons.shapePolyline, tip: qsTr("Polyline: click points, double-click or Return to finish") },
                    { icon: Icons.shapePolygon, tip: qsTr("Polygon: click points, double-click or Return to finish") }
                ]
                KButton {
                    required property var modelData
                    required property int index
                    width: 40; height: 34; iconSize: 24
                    icon: modelData.icon; tip: modelData.tip
                    checked: canvas.shapeKind === index
                    onClicked: canvas.shapeKind = index
                }
            }
        }
        Tool { icon: Icons.select; tip: qsTr("Selection (M)"); checked: canvas.mode === 9; onClicked: canvas.mode = 9 }
        Sep {}
        Tool { icon: Icons.undo; tip: qsTr("Undo"); enabled: canvas.canUndo; onClicked: canvas.undo() }
        Tool { icon: Icons.redo; tip: qsTr("Redo"); enabled: canvas.canRedo; onClicked: canvas.redo() }
    }
}
