// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import "theme.js" as T

// A small text button, as under the pressure curve graph; dimmed and
// inactive when not `enabled`. Space presses it when it has focus (it
// takes no part in Qt's tab focus chain: the dialog using it decides).
Rectangle {
    id: b
    property string text
    signal clicked()
    width: Math.max(90, label.implicitWidth + 20)
    height: 26
    radius: 4
    color: area.pressed ? T.tab : T.button
    border.color: activeFocus ? T.accent : T.buttonBorder
    border.width: activeFocus ? 2 : 1
    opacity: enabled ? 1 : 0.5
    Keys.onSpacePressed: b.clicked()
    Accessible.role: Accessible.Button
    Accessible.name: b.text
    Text {
        id: label
        anchors.centerIn: parent
        text: b.text
        font.pixelSize: 13
        color: T.text
    }
    MouseArea {
        id: area
        anchors.fill: parent
        onClicked: b.clicked()
    }
}
