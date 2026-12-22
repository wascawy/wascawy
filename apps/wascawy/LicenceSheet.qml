// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import Wascawy
import "theme.js" as T

// Help ▸ Licences: Wascawy's licence and those of everything built into it
// (LICENCES.txt, made by packaging/licences.py). The text is loaded when
// the sheet opens and dropped when it closes. Escape or a click outside
// closes it.
Popup {
    id: sheet
    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(parent.width - 40, 760)
    height: parent.height - 60
    modal: true
    focus: true
    padding: 22
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

    onAboutToShow: body.text = Licences.text()
    onClosed: body.text = ""

    background: Rectangle {
        color: T.panel
        radius: 7
        border.color: T.panelBorder
        HoverHandler { cursorShape: Qt.ArrowCursor }
    }

    contentItem: Column {
        spacing: 14
        Text { id: title; text: qsTr("Licenses"); font.pixelSize: 17; font.bold: true; color: T.text }
        ScrollView {
            width: parent.width
            height: parent.height - title.height - parent.spacing
            clip: true
            TextArea {
                id: body
                readOnly: true
                selectByMouse: true
                wrapMode: TextEdit.Wrap
                font.family: Qt.platform.os === "osx" || Qt.platform.os === "ios" ? "Menlo"
                    : Qt.platform.os === "windows" ? "Consolas" : "monospace"
                font.pixelSize: 12
                color: T.text
                background: Rectangle { color: T.field; border.color: T.divider }
            }
        }
    }
}
