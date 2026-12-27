// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import "theme.js" as T
import "panels.js" as Fit
import "icons.js" as Icons

// The panels over the canvas. Kept in their own file so that, in dev mode
// (WASCAWY_QML_DIR), they can be reloaded from the source tree on save
// while the canvas and document stay open.
Item {
    id: layer
    required property var app
    required property var canvas

    ColorPanel { id: colorPanel; app: layer.app; fit: 0.5; visible: app.panelsVisible && app.showColorPanel; squeeze: layer.squeeze(0) }
    BrushPanel { id: brushPanel; app: layer.app; fit: 0.5; dockBottom: true; visible: app.panelsVisible && app.showBrushPanel; squeeze: layer.squeeze(1) }
    ToolStrip { id: toolStrip; app: layer.app; canvas: layer.canvas; fit: 0.7; dockRight: true; visible: app.panelsVisible && app.showToolbar; squeeze: layer.squeeze(2) }
    LayersPanel { id: layersPanel; app: layer.app; canvas: layer.canvas; fit: 0.667; dockRight: true; dockBottom: true; expanded: true; visible: app.panelsVisible && app.showLayerPanel; squeeze: layer.squeeze(3) }

    // Where the menu opens from (off macOS): the tool strip's button, or,
    // while the tool strip is hidden, a button of its own in the top right
    // corner. That one stays (dimmed) when the interface is hidden, so a
    // tablet with no keyboard can always get the menus back.
    readonly property Item menuButton: toolStrip.visible ? toolStrip.menuButton : floatingMenu
    Rectangle {
        id: floatingMenu
        property bool blocksPen: true
        visible: app.useMenuButton && !toolStrip.visible
        opacity: app.panelsVisible ? 1 : 0.5
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 12
        scale: app.uiScale
        transformOrigin: Item.TopRight
        width: 34
        height: 34
        radius: 7
        color: T.panel
        border.color: T.panelBorder
        HoverHandler { cursorShape: Qt.ArrowCursor }
        KButton {
            anchors.fill: parent
            icon: Icons.menu
            iconSize: 22
            tip: qsTr("Menu (F10)")
            onClicked: app.openMainMenu(floatingMenu)
        }
    }

    // Panels that would run into each other shrink to fit (panels.js).
    readonly property var panelInfo: [colorPanel, brushPanel, toolStrip, layersPanel].map(p => ({
        visible: p.visible, right: p.dockRight, bottom: p.dockBottom, mx: p.mx, my: p.my,
        w: p.width * p.baseScale, h: p.height * p.baseScale
    }))
    function squeeze(i) {
        return Fit.squeeze(panelInfo, i, layer.width, layer.height)
    }

    Rectangle {
        id: flyout
        property bool blocksPen: true
        visible: app.flyoutAnchor !== null && brushPanel.visible && !brushPanel.expanded
        readonly property point at: app.flyoutAnchor
            ? app.flyoutAnchor.mapToItem(layer, app.flyoutAnchor.width, 0) : Qt.point(0, 0)
        scale: brushPanel.scale
        transformOrigin: Item.TopLeft
        x: brushPanel.x + brushPanel.shownWidth + 6
        y: at.y + (app.flyoutAnchor ? app.flyoutAnchor.height * scale / 2 : 0) - height * scale / 2
        width: 270
        height: 42
        radius: 6
        color: T.panel
        border.color: T.panelBorder
        // Presses beside the slider stay off the canvas (see KPanel).
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
        KSlider {
            anchors.fill: parent
            anchors.leftMargin: 12
            anchors.rightMargin: 12
            from: app.flyoutKind === "size" ? 0.05 : 0.01
            to: 1
            value: app.flyoutKind === "size" ? app.sizeToPos(app.slot.size) : app.slot.opacity
            onMoved: {
                if (app.flyoutKind === "size") app.setMaxSize(app.posToSize(value))
                else app.updateSlot({ opacity: value })
            }
        }
    }

    // Transient messages (couldn't open, couldn't save, file notes).
    Rectangle {
        property bool blocksPen: true
        visible: canvas.status !== ""
        anchors.horizontalCenter: layer.horizontalCenter
        anchors.bottom: layer.bottom
        anchors.bottomMargin: 16
        width: statusText.implicitWidth + 28
        height: 34
        radius: 17
        color: "#cc333333"
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
        Text { id: statusText; anchors.centerIn: parent; text: canvas.status; color: "white"; font.pixelSize: 14 }
    }

}
