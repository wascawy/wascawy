// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T
import "icons.js" as Icons
import "numbers.js" as Numbers

// Layers and pins (saved views). Compact form: two buttons that open it.
KPanel {
    id: panel
    required property var app
    required property var canvas
    property int tab: 0
    cornerSide: expanded ? "left" : "none"

    readonly property var activeInfo: {
        const ls = canvas.layers
        for (let i = 0; i < ls.length; ++i)
            if (ls[i].index === canvas.activeLayer)
                return ls[i]
        return null
    }

    component Tab: Rectangle {
        id: t
        property bool active
        property string icon
        property string label
        signal clicked
        width: 165
        height: 52
        color: active ? T.panel : T.tab
        border.color: T.divider
        Row {
            // Labelled tabs are left-aligned, like Mischief's; icon-only ones centred.
            anchors.verticalCenter: parent.verticalCenter
            x: t.label !== "" ? 8 / panel.fit : (parent.width - width) / 2
            spacing: 10
            KIcon { path: t.icon; width: 28; height: 28; anchors.verticalCenter: parent.verticalCenter }
            Text { text: t.label; font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
        }
        MouseArea { anchors.fill: parent; onClicked: t.clicked() }
    }
    component Divider: Rectangle { width: 330; height: 1; color: T.divider }
    component Bar: KButton { width: 44; height: 50; iconSize: 26 }

    // ---- Compact ----
    Column {
        visible: !panel.expanded
        width: 52
        bottomPadding: 6
        KButton {
            anchors.horizontalCenter: parent.horizontalCenter
            icon: Icons.pin; tip: qsTr("Pins")
            onClicked: { panel.tab = 1; panel.expanded = true }
        }
        KButton {
            anchors.horizontalCenter: parent.horizontalCenter
            icon: Icons.layers; tip: qsTr("Layers")
            onClicked: { panel.tab = 0; panel.expanded = true }
        }
    }

    // ---- Full ----
    Column {
        visible: panel.expanded
        width: 330
        Row {
            Tab { active: panel.tab === 0; icon: Icons.layers; label: qsTr("Layers"); onClicked: panel.tab = 0 }
            Tab { active: panel.tab === 1; icon: Icons.pin; label: qsTr("Pins"); onClicked: panel.tab = 1 }
        }

        // Layers
        Column {
            visible: panel.tab === 0
            Row {
                leftPadding: 6
                Bar { icon: Icons.plus; tip: qsTr("New layer"); onClicked: canvas.addLayer() }
                // Layer tools: drag on the canvas (they pivot on its centre).
                Bar { icon: Icons.fit; tip: qsTr("Scale layer: drag up or down"); checked: canvas.mode === 4; onClicked: canvas.mode = 4 }
                Bar { icon: Icons.pan; tip: qsTr("Move layer: drag, or arrow keys"); checked: canvas.mode === 5; onClicked: canvas.mode = 5 }
                Bar { icon: Icons.rotate; tip: qsTr("Rotate layer: drag around the center"); checked: canvas.mode === 6; onClicked: canvas.mode = 6 }
                Bar {
                    icon: Icons.mergeDown; tip: qsTr("Merge down")
                    // Not on the bottom layer (the list runs top to bottom).
                    enabled: canvas.layers.length > 1
                             && canvas.layers[canvas.layers.length - 1].index !== canvas.activeLayer
                    onClicked: canvas.mergeActiveLayerDown()
                }
                Bar { icon: Icons.clearLayer; tip: qsTr("Clear layer"); onClicked: canvas.clearActiveLayer() }
                Bar { icon: Icons.trash; tip: qsTr("Delete layer"); onClicked: canvas.deleteActiveLayer() }
            }
            Divider {}
            Column {
                padding: 14
                spacing: 6
                Item {
                    width: 302
                    height: 28
                    Text { text: qsTr("Opacity:"); font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
                    KField {
                        anchors.right: parent.right
                        //: A percentage, as in the layer opacity field.
                        text: panel.activeInfo ? qsTr("%1%").arg(Math.round(panel.activeInfo.opacity * 100)) : ""
                        onCommitted: v => {
                            const n = Numbers.parse(v)
                            if (!isNaN(n)) canvas.setLayerOpacity(canvas.activeLayer, Math.max(0, Math.min(100, n)) / 100)
                        }
                    }
                }
                KSlider {
                    width: 302
                    from: 0; to: 1
                    value: panel.activeInfo ? panel.activeInfo.opacity : 1
                    onMoved: canvas.setLayerOpacity(canvas.activeLayer, value)
                }
            }
            Divider {}
            ListView {
                id: list
                width: 330
                height: Math.min(count, 4) * 64
                clip: true
                model: canvas.layers
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ScrollBar { policy: list.count > 4 ? ScrollBar.AlwaysOn : ScrollBar.AsNeeded }
                delegate: Rectangle {
                    id: row
                    required property var modelData
                    readonly property bool active: modelData.index === canvas.activeLayer
                    property bool renaming: false
                    width: 330
                    height: 64
                    color: active ? T.selectedFill : T.panel
                    Rectangle { visible: row.active; width: 4; height: parent.height; color: T.accent }
                    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: T.divider }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: canvas.activeLayer = row.modelData.index
                        onDoubleClicked: row.renaming = true
                    }
                    KButton {
                        x: 6
                        anchors.verticalCenter: parent.verticalCenter
                        icon: row.modelData.visible ? Icons.eye : Icons.eyeOff
                        tip: row.modelData.visible ? qsTr("Hide layer") : qsTr("Show layer")
                        onClicked: canvas.setLayerVisible(row.modelData.index, !row.modelData.visible)
                    }
                    Rectangle {
                        x: 54
                        anchors.verticalCenter: parent.verticalCenter
                        width: 70; height: 50
                        color: "white"
                        border.color: "#8b8984"
                        opacity: row.modelData.visible ? 1 : 0.5
                        Image {
                            anchors.fill: parent
                            anchors.margins: 1
                            // Depends on thumbRevision so it re-reads the URL.
                            source: canvas.thumbRevision >= 0 ? canvas.thumbnailUrl(row.modelData.index) : ""
                            smooth: true
                            cache: false
                        }
                    }
                    Text {
                        visible: !row.renaming
                        x: 140
                        width: 180
                        anchors.verticalCenter: parent.verticalCenter
                        text: row.modelData.name
                        elide: Text.ElideRight
                        font.pixelSize: panel.fontSize
                        color: row.modelData.visible ? T.text : "#8b8984"
                    }
                    KField {
                        visible: row.renaming
                        x: 136
                        width: 180
                        anchors.verticalCenter: parent.verticalCenter
                        text: row.modelData.name
                        onVisibleChanged: if (visible) { forceActiveFocus(); selectAll() }
                        onCommitted: v => { row.renaming = false; canvas.renameLayer(row.modelData.index, v) }
                    }
                }
            }
            Rectangle {
                width: 330
                height: 60
                color: T.panel
                Rectangle {
                    x: 14
                    anchors.verticalCenter: parent.verticalCenter
                    width: 54; height: 40
                    color: "white"
                    border.color: "#8b8984"
                }
                Text { x: 88; anchors.verticalCenter: parent.verticalCenter; text: qsTr("Paper"); font.pixelSize: panel.fontSize; color: T.text }
            }
            Divider {}
            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                KButton { width: 36; height: 30; iconSize: 20; icon: Icons.up; tip: qsTr("Move layer up"); onClicked: canvas.moveActiveLayer(true) }
                KButton { width: 36; height: 30; iconSize: 20; icon: Icons.down; tip: qsTr("Move layer down"); onClicked: canvas.moveActiveLayer(false) }
            }
        }

        // Pins
        Column {
            visible: panel.tab === 1
            readonly property int count: canvas.pins.length
            Row {
                leftPadding: 6
                Bar { icon: Icons.plus; tip: qsTr("Pin this view"); onClicked: app.newPin() }
                Bar {
                    icon: Icons.trash; tip: qsTr("Delete pin")
                    enabled: canvas.pins.length > 0
                    onClicked: { canvas.removePin(app.selectedPin); app.selectedPin = Math.max(0, app.selectedPin - 1) }
                }
                Bar { icon: Icons.goToPin; tip: qsTr("Go to pin"); enabled: canvas.pins.length > 0; onClicked: app.goToPin(app.selectedPin) }
                Bar { icon: Icons.first; tip: qsTr("First pin"); enabled: canvas.pins.length > 0; onClicked: app.goToPin(0) }
                Bar {
                    icon: Icons.prev; tip: qsTr("Previous pin"); enabled: canvas.pins.length > 0
                    onClicked: app.goToPin(app.selectedPin - 1)
                }
                Bar {
                    icon: Icons.next; tip: qsTr("Next pin"); enabled: canvas.pins.length > 0
                    onClicked: app.goToPin(app.selectedPin + 1)
                }
                Bar {
                    icon: Icons.last; tip: qsTr("Last pin"); enabled: canvas.pins.length > 0
                    onClicked: app.goToPin(canvas.pins.length - 1)
                }
            }
            Divider {}
            ListView {
                id: pinList
                width: 330
                height: Math.max(1, Math.min(count, 5)) * 52
                clip: true
                model: canvas.pins
                boundsBehavior: Flickable.StopAtBounds
                delegate: Rectangle {
                    id: pinRow
                    required property var modelData
                    required property int index
                    width: 330
                    height: 52
                    color: index === app.selectedPin ? T.selectedFill : T.panel
                    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: T.divider }
                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        x: 14
                        spacing: 10
                        Text { text: pinRow.index + 1; font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
                        KIcon { path: Icons.pin; width: 28; height: 28; anchors.verticalCenter: parent.verticalCenter }
                        Rectangle { width: 1; height: 34; color: T.divider }
                        Text { text: pinRow.modelData.name; font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
                    }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: app.selectedPin = pinRow.index
                        onDoubleClicked: canvas.goToPin(pinRow.index)
                    }
                }
            }
        }
    }
}
