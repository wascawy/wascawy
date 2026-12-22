// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T
import "numbers.js" as Numbers

// File ▸ Export, first step: the image size, like Mischief's Export
// Document Size dialog (SketchImageWidth.nib): pixels, or inches at a
// resolution. The size keeps the window's shape, as the image shows the
// window's view. Next asks where to save it (PNG or JPEG).
Popup {
    id: dialog
    // The window's size in pixels (the default image size).
    property size windowSize: Qt.size(1, 1)
    // Image size ÷ window size, kept for the next export.
    property real factor: 1
    property bool inches: false
    property real resolution: 72
    readonly property int pixelWidth: Math.max(1, Math.round(windowSize.width * factor))
    readonly property int pixelHeight: Math.max(1, Math.round(windowSize.height * factor))
    signal accepted(int width, int height)

    parent: Overlay.overlay
    anchors.centerIn: parent
    modal: true
    focus: true
    padding: 22
    closePolicy: Popup.CloseOnEscape

    function show(size) {
        windowSize = size
        open()
    }
    function shown(px) {
        return inches ? Numbers.text(px / resolution, 2) : String(px)
    }
    // A width or height typed in the current units.
    function setSide(text, side) {
        const v = Numbers.parse(text)
        if (!(v > 0))
            return
        const px = inches ? v * resolution : v
        factor = px / side
    }

    background: Rectangle {
        color: T.panel
        radius: 7
        border.color: T.panelBorder
        HoverHandler { cursorShape: Qt.ArrowCursor }
    }

    component Label: Text {
        font.pixelSize: 13
        color: T.text
        verticalAlignment: Text.AlignVCenter
        height: 26
    }
    component Field: TextField {
        width: 90
        height: 26
        font.pixelSize: 13
        color: T.text
        selectByMouse: true
        horizontalAlignment: Text.AlignRight
        validator: DoubleValidator { bottom: 0.01; decimals: 2; notation: DoubleValidator.StandardNotation }
        background: Rectangle { color: T.field; border.color: "#8d8b86" }
    }
    component Choice: Rectangle {
        id: choice
        property string label
        property bool chosen
        signal clicked()
        // Wider for a longer label (translations).
        width: Math.max(80, choiceText.implicitWidth + 16)
        height: 26
        radius: 4
        color: chosen ? T.selectedFill : T.button
        border.color: chosen ? T.accent : T.buttonBorder
        Text { id: choiceText; anchors.centerIn: parent; text: choice.label; font.pixelSize: 13; color: T.text }
        MouseArea { anchors.fill: parent; onClicked: choice.clicked() }
    }

    component DialogButton: Rectangle {
        id: button
        property string label
        property bool primary: false
        signal clicked()
        width: Math.max(90, buttonText.implicitWidth + 24)
        height: 28
        radius: 5
        color: primary ? (area.pressed ? Qt.darker(T.accent, 1.15) : T.accent) : (area.pressed ? T.tab : T.button)
        border.color: primary ? Qt.darker(T.accent, 1.2) : T.buttonBorder
        Text { id: buttonText; anchors.centerIn: parent; text: button.label; font.pixelSize: 13; color: button.primary ? "white" : T.text }
        MouseArea { id: area; anchors.fill: parent; onClicked: button.clicked() }
    }

    contentItem: Column {
        spacing: 12
        Text { text: qsTr("Export Image"); font.pixelSize: 17; font.bold: true; color: T.text }
        Row {
            spacing: 6
            Choice { label: qsTr("Pixels"); chosen: !dialog.inches; onClicked: dialog.inches = false }
            Choice { label: qsTr("Inches"); chosen: dialog.inches; onClicked: dialog.inches = true }
        }
        Grid {
            columns: 3
            columnSpacing: 10
            rowSpacing: 8
            Label { text: qsTr("Width:") }
            Field {
                id: widthField
                text: dialog.shown(dialog.pixelWidth)
                onEditingFinished: dialog.setSide(text, dialog.windowSize.width)
            }
            Label { text: dialog.inches ? qsTranslate("Units", "in", "inches") : qsTranslate("Units", "px", "pixels") }
            Label { text: qsTr("Height:") }
            Field {
                id: heightField
                text: dialog.shown(dialog.pixelHeight)
                onEditingFinished: dialog.setSide(text, dialog.windowSize.height)
            }
            Label { text: dialog.inches ? qsTranslate("Units", "in", "inches") : qsTranslate("Units", "px", "pixels") }
            Label { text: qsTr("Resolution:"); visible: dialog.inches }
            Field {
                visible: dialog.inches
                text: Numbers.text(dialog.resolution, 2, true)
                onEditingFinished: if (Numbers.parse(text) > 0) dialog.resolution = Numbers.parse(text)
            }
            Label { text: qsTr("pixels/inch"); visible: dialog.inches }
        }
        Label {
            visible: dialog.inches
            text: qsTr("%1 × %2 pixels").arg(dialog.pixelWidth).arg(dialog.pixelHeight)
            color: "#6a6966"
        }
        Row {
            spacing: 8
            anchors.right: parent.right
            DialogButton { label: qsTr("Cancel"); onClicked: dialog.close() }
            DialogButton {
                label: qsTr("Next…")
                primary: true
                onClicked: {
                    // Take a value still being typed.
                    if (widthField.activeFocus) dialog.setSide(widthField.text, dialog.windowSize.width)
                    if (heightField.activeFocus) dialog.setSide(heightField.text, dialog.windowSize.height)
                    dialog.close()
                    dialog.accepted(dialog.pixelWidth, dialog.pixelHeight)
                }
            }
        }
    }
}
