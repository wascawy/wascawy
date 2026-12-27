// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Window
import "theme.js" as T
import "icons.js" as Icons

// A floating panel docked to the nearest window corner. Drag the dotted
// grip to move it; the corner button switches between compact and full.
Rectangle {
    id: panel
    property bool expanded: false
    // The canvas leaves pen presses on panels to them (see DocCanvas).
    property bool blocksPen: true
    property bool dockRight: false
    property bool dockBottom: false
    property real mx: 12
    property real my: 12
    // Where the expand/collapse button sits: "right", "left" or "none".
    property string cornerSide: "right"
    default property alias content: body.data

    // `fit` scales this panel's layout to Mischief's size; the window's
    // uiScale (Panel Size menu) enlarges all panels together.
    property real fit: 1
    // Shrinks the panel when the window is too small for it and the panel
    // across from it (set by Panels.qml; see panels.js).
    property real squeeze: 1
    // Text size in this panel's units: about 10 px on screen, like Mischief.
    readonly property real fontSize: 10.5 / fit
    // Size on screen before squeezing.
    readonly property real baseScale: fit * (Window.window && Window.window.uiScale ? Window.window.uiScale : 1)
    scale: baseScale * squeeze
    transformOrigin: Item.TopLeft
    readonly property real shownWidth: width * scale
    readonly property real shownHeight: height * scale
    // Docked to a corner, and kept inside the window (as Mischief does).
    x: Math.max(0, Math.min(parent.width - shownWidth, dockRight ? parent.width - shownWidth - mx : mx))
    y: Math.max(0, Math.min(parent.height - shownHeight, dockBottom ? parent.height - shownHeight - my : my))
    // Sized by the visible content only (compact and full forms swap).
    readonly property size contentSize: {
        let w = 0, h = 0
        for (const c of body.children)
            if (c.visible) { w = Math.max(w, c.x + c.width); h = Math.max(h, c.y + c.height) }
        return Qt.size(w, h)
    }
    implicitWidth: Math.max(contentSize.width, 40)
    implicitHeight: header.height + contentSize.height
    color: T.panel
    radius: 7
    border.color: T.panelBorder
    border.width: 1
    // The canvas's drawing cursor (Preferences) stays off the panels.
    HoverHandler { cursorShape: Qt.ArrowCursor }
    // Takes presses that miss the panel's controls (its padding, the gaps,
    // the header), so they don't fall through to the canvas as strokes. A
    // pen press the canvas leaves to a panel arrives here as a mouse press.
    // Below everything else, so the controls and the header's drag go first.
    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
    }

    function moveTo(nx, ny) {
        const p = parent
        nx = Math.max(0, Math.min(p.width - shownWidth, nx))
        ny = Math.max(0, Math.min(p.height - shownHeight, ny))
        dockRight = nx + shownWidth / 2 > p.width / 2
        dockBottom = ny + shownHeight / 2 > p.height / 2
        mx = dockRight ? p.width - shownWidth - nx : nx
        my = dockBottom ? p.height - shownHeight - ny : ny
    }

    Item {
        id: header
        width: parent.width
        height: 13 / panel.fit
        Text {
            text: "•••"
            color: "#8a8883"
            font.pixelSize: 7 / panel.fit
            font.letterSpacing: 1
            anchors.verticalCenter: parent.verticalCenter
            x: panel.cornerSide === "none" ? (parent.width - width) / 2
               : panel.cornerSide === "left" ? parent.width - width - 10 : 10
        }
        KIcon {
            visible: panel.cornerSide !== "none"
            path: panel.expanded ? Icons.collapse : Icons.expand
            width: 11 / panel.fit
            height: 11 / panel.fit
            lineWidth: 2.4
            color: "#4a4945"
            anchors.verticalCenter: parent.verticalCenter
            x: panel.cornerSide === "left" ? 6 : parent.width - width - 6
            // Mirrored on the left so the arrow points along the panel's corner.
            transform: Scale { origin.x: 5.5 / panel.fit; xScale: panel.cornerSide === "left" ? -1 : 1 }
            MouseArea {
                anchors.fill: parent
                anchors.margins: -6
                onClicked: panel.expanded = !panel.expanded
            }
        }
        DragHandler {
            target: null
            property real sx
            property real sy
            onActiveChanged: if (active) { sx = panel.x; sy = panel.y }
            onTranslationChanged: if (active) panel.moveTo(sx + translation.x, sy + translation.y)
        }
        Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: T.divider }
    }
    Item {
        id: body
        y: header.height
        width: panel.contentSize.width
        height: panel.contentSize.height
        clip: true
    }
}
