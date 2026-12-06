// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

// Preferences (Cmd+K), like Mischief's (SketchPreferences.nib): the cursor
// while drawing, freehand curve smoothing, and whether the brush width
// scales with the canvas zoom. Mischief's usage-data and splash-screen
// choices are left out: Wascawy has neither. Changes apply on OK; Defaults
// picks Mischief's defaults (system cursor, default smoothing, no scaling).
Popup {
    id: dialog
    // 0 brush size, 1 crosshair, 2 none, 3 system (DocCanvas.cursorStyle).
    property int cursorStyle: 3
    // 0 default, 1 smooth, 2 smoother, 3 smoothest.
    property int smoothing: 0
    property bool scaleBrush: false
    signal accepted(int cursorStyle, int smoothing, bool scaleBrush)

    parent: Overlay.overlay
    anchors.centerIn: parent
    modal: true
    focus: true
    padding: 22
    closePolicy: Popup.CloseOnEscape

    // Opens with the current settings.
    function show(cursor, smooth, scale) {
        cursorStyle = cursor
        smoothing = smooth
        scaleBrush = scale
        open()
    }

    background: Rectangle {
        color: T.panel
        radius: 7
        border.color: T.panelBorder
        // The canvas's drawing cursor stays off the dialog.
        HoverHandler { cursorShape: Qt.ArrowCursor }
    }

    component Heading: Text {
        font.pixelSize: 13
        font.bold: true
        color: T.text
    }
    component Choice: Rectangle {
        id: choice
        property string label
        property bool chosen
        signal clicked()
        width: 92
        height: 26
        radius: 4
        color: chosen ? T.selectedFill : T.button
        border.color: chosen ? T.accent : T.buttonBorder
        Text { anchors.centerIn: parent; text: choice.label; font.pixelSize: 13; color: T.text }
        MouseArea { anchors.fill: parent; onClicked: choice.clicked() }
    }
    component DialogButton: Rectangle {
        id: button
        property string label
        property bool primary: false
        signal clicked()
        width: 90
        height: 28
        radius: 5
        color: primary ? (area.pressed ? Qt.darker(T.accent, 1.15) : T.accent) : (area.pressed ? T.tab : T.button)
        border.color: primary ? Qt.darker(T.accent, 1.2) : T.buttonBorder
        Text { anchors.centerIn: parent; text: button.label; font.pixelSize: 13; color: button.primary ? "white" : T.text }
        MouseArea { id: area; anchors.fill: parent; onClicked: button.clicked() }
    }

    contentItem: Column {
        spacing: 10
        Text { text: "Preferences"; font.pixelSize: 17; font.bold: true; color: T.text; bottomPadding: 4 }
        Heading { text: "Cursor" }
        Row {
            spacing: 6
            Repeater {
                model: ["Brush Size", "Crosshair", "None", "System"]
                Choice {
                    id: cursorChoice
                    required property int index
                    required property string modelData
                    label: cursorChoice.modelData
                    chosen: dialog.cursorStyle === cursorChoice.index
                    onClicked: dialog.cursorStyle = cursorChoice.index
                }
            }
        }
        Heading { text: "Freehand curve smoothing"; topPadding: 6 }
        Row {
            spacing: 6
            Repeater {
                model: ["Default", "Smooth", "Smoother", "Smoothest"]
                Choice {
                    id: smoothChoice
                    required property int index
                    required property string modelData
                    label: smoothChoice.modelData
                    chosen: dialog.smoothing === smoothChoice.index
                    onClicked: dialog.smoothing = smoothChoice.index
                }
            }
        }
        Heading { text: "Scale brush width with canvas zoom"; topPadding: 6 }
        Row {
            spacing: 6
            Choice { label: "On"; chosen: dialog.scaleBrush; onClicked: dialog.scaleBrush = true }
            Choice { label: "Off"; chosen: !dialog.scaleBrush; onClicked: dialog.scaleBrush = false }
        }
        Item { width: 1; height: 6 }
        Item {
            width: 4 * 92 + 3 * 6
            height: 28
            DialogButton {
                label: "Defaults"
                onClicked: {
                    dialog.cursorStyle = 3
                    dialog.smoothing = 0
                    dialog.scaleBrush = false
                }
            }
            Row {
                spacing: 8
                anchors.right: parent.right
                DialogButton { label: "Cancel"; onClicked: dialog.close() }
                DialogButton {
                    label: "OK"
                    primary: true
                    onClicked: {
                        dialog.close()
                        dialog.accepted(dialog.cursorStyle, dialog.smoothing, dialog.scaleBrush)
                    }
                }
            }
        }
    }
}
