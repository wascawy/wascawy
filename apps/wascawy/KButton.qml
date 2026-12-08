// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

// Icon button; `checked` shows the accent outline used for the current tool.
Item {
    id: b
    property string icon
    property string text
    property bool checked: false
    property real iconSize: 26
    property real iconLine: 1.4
    property string tip
    signal clicked
    implicitWidth: 44
    implicitHeight: 44
    opacity: enabled ? 1 : 0.3

    Rectangle {
        anchors.fill: parent
        anchors.margins: 3
        radius: 5
        color: b.checked ? T.selectedFill : ma.pressed ? "#d2d1cd" : "transparent"
        border.color: b.checked ? T.accent : "transparent"
        border.width: 1.5
    }
    Row {
        anchors.centerIn: parent
        spacing: 8
        KIcon { path: b.icon; lineWidth: b.iconLine; width: b.iconSize; height: b.iconSize; anchors.verticalCenter: parent.verticalCenter }
        Text {
            visible: b.text !== ""
            text: b.text
            color: T.text
            font.pixelSize: 16
            anchors.verticalCenter: parent.verticalCenter
        }
    }
    MouseArea {
        id: ma
        anchors.fill: parent
        onClicked: b.clicked()
    }
    // The tooltip shows on hover by a mouse or trackpad only: a tap on a
    // touch screen (finger or pen) arrives as a mouse press that never
    // leaves, so the tooltip would come up after the tap and stay.
    HoverHandler {
        id: hover
        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
    }
    ToolTip.visible: hover.hovered && b.tip !== ""
    ToolTip.text: b.tip
    ToolTip.delay: 700
}
