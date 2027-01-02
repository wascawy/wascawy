// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import "theme.js" as T
import "icons.js" as Icons
import "numbers.js" as Numbers

// Brushes and erasers: six slots each. Compact: slots plus size and
// opacity buttons. Full: preview, size range and opacity, slots, presets.
KPanel {
    id: panel
    required property var app
    readonly property var s: app.slot

    // A brush size: one decimal place below 10 px, in the system's format.
    function sizeText(px) {
        const v = px < 10 ? Math.round(px * 10) / 10 : Math.round(px)
        return Numbers.text(v, 1, true)
    }

    component Tab: Rectangle {
        id: tab
        property bool active
        property string icon
        property string label
        signal clicked
        height: 52
        color: active ? T.panel : T.tab
        border.color: T.divider
        Row {
            // Labelled tabs are left-aligned, like Mischief's; icon-only ones centred.
            anchors.verticalCenter: parent.verticalCenter
            x: tab.label !== "" ? 8 / panel.fit : (parent.width - width) / 2
            spacing: 10
            KIcon { path: tab.icon; width: 30; height: 30; anchors.verticalCenter: parent.verticalCenter }
            Text { visible: tab.label !== ""; text: tab.label; font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
        }
        MouseArea { anchors.fill: parent; onClicked: tab.clicked() }
    }
    component Slot: Rectangle {
        id: slot
        property var brush
        property bool selected
        signal clicked
        width: 106
        height: 38
        radius: 3
        color: selected ? T.selectedFill : T.button
        border.color: selected ? T.accent : T.buttonBorder
        border.width: selected ? 1.5 : 1
        Image {
            anchors.fill: parent
            anchors.margins: 2
            source: slot.brush ? panel.app.previewUrl(slot.brush, panel.app.erasing, slot.color) : ""
            sourceSize: Qt.size(width, height)
            asynchronous: true
        }
        MouseArea { anchors.fill: parent; onClicked: slot.clicked() }
    }
    component ValueButton: Rectangle {
        id: vb
        property string label
        signal clicked
        width: 108
        height: 34
        color: T.button
        border.color: panel.app.flyoutAnchor === vb ? T.accent : T.buttonBorder
        border.width: panel.app.flyoutAnchor === vb ? 1.5 : 1
        Text { anchors.centerIn: parent; text: vb.label; font.pixelSize: panel.fontSize; color: T.text }
        MouseArea { anchors.fill: parent; onClicked: vb.clicked() }
    }
    component Divider: Rectangle { width: parent.width; height: 1; color: T.divider }

    // ---- Compact ----
    Column {
        visible: !panel.expanded
        width: 142
        Row {
            Tab { width: 71; active: !app.erasing; icon: Icons.brush; onClicked: app.erasing = false }
            Tab { width: 71; active: app.erasing; icon: Icons.eraser; onClicked: app.erasing = true }
        }
        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            topPadding: 12
            bottomPadding: 12
            spacing: 8
            Repeater {
                model: app.slots
                delegate: Slot {
                    required property var modelData
                    required property int index
                    brush: modelData
                    selected: index === app.slotIndex
                    onClicked: app.selectSlot(index)
                }
            }
        }
        Divider {}
        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            topPadding: 12
            bottomPadding: 12
            spacing: 10
            ValueButton {
                id: sizeButton
                label: qsTranslate("Units", "%1 px").arg(panel.sizeText(panel.s.size))
                onClicked: app.toggleFlyout(sizeButton, "size")
            }
            ValueButton {
                id: opacityButton
                //: A percentage, as on the brush panel's opacity button.
                label: qsTr("%1 %").arg(Math.round(panel.s.opacity * 100))
                onClicked: app.toggleFlyout(opacityButton, "opacity")
            }
        }
    }

    // ---- Full ----
    Column {
        visible: panel.expanded
        width: 372
        Row {
            Tab { width: 186; active: !app.erasing; icon: Icons.brush; label: qsTr("Brushes"); onClicked: app.erasing = false }
            Tab { width: 186; active: app.erasing; icon: Icons.eraser; label: qsTr("Erasers"); onClicked: app.erasing = true }
        }
        Column {
            padding: 16
            spacing: 8
            Rectangle {
                width: 340
                height: 118
                color: app.erasing ? "#b4b4b4" : "white"
                border.color: "#9a9893"
                Image {
                    anchors.fill: parent
                    anchors.margins: 1
                    source: panel.expanded ? app.previewUrl(panel.s, app.erasing, parent.color) : ""
                    sourceSize: Qt.size(width, height)
                    asynchronous: true
                }
            }
            Item {
                width: 340
                height: 30
                Text { text: qsTr("Size:"); font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
                Row {
                    anchors.right: parent.right
                    spacing: 8
                    KField {
                        text: panel.sizeText(panel.s.size * (1 - panel.s.sizeMin))
                        onCommitted: v => app.setMinSize(Numbers.parse(v))
                    }
                    KField {
                        text: panel.sizeText(panel.s.size)
                        onCommitted: v => app.updateSlot({ size: Math.max(0.5, Numbers.parse(v) || panel.s.size) })
                    }
                }
            }
            KRangeSlider {
                width: 340
                from: 0
                to: 1
                first.value: app.sizeToPos(panel.s.size * (1 - panel.s.sizeMin))
                second.value: app.sizeToPos(panel.s.size)
                first.onMoved: app.setMinSize(app.posToSize(first.value))
                second.onMoved: app.setMaxSize(app.posToSize(second.value))
            }
            Item {
                width: 340
                height: 30
                Text { text: qsTr("Opacity:"); font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
                KField {
                    anchors.right: parent.right
                    text: Math.round(panel.s.opacity * 100)
                    onCommitted: v => { const n = Numbers.parse(v); if (!isNaN(n)) app.updateSlot({ opacity: Math.max(0.01, Math.min(1, n / 100)) }) }
                }
            }
            KSlider {
                width: 340
                from: 0.01
                to: 1
                value: panel.s.opacity
                onMoved: app.updateSlot({ opacity: value })
            }
        }
        Divider {}
        Grid {
            columns: 3
            padding: 16
            spacing: 11
            Repeater {
                model: app.slots
                delegate: Slot {
                    required property var modelData
                    required property int index
                    brush: modelData
                    selected: index === app.slotIndex
                    onClicked: app.selectSlot(index)
                }
            }
        }
        Divider {}
        Text { text: qsTr("Presets"); font.pixelSize: panel.fontSize; color: T.text; leftPadding: 16; topPadding: 12; bottomPadding: 12 }
        Divider {}
        Grid {
            columns: 3
            padding: 12
            spacing: 6
            Repeater {
                model: app.presets
                delegate: Rectangle {
                    id: preset
                    required property var modelData
                    required property int index
                    readonly property bool selected: index === app.presetIndex
                    width: 110
                    height: 40
                    radius: 3
                    color: selected ? T.selectedFill : T.panel
                    border.color: T.accent
                    border.width: selected ? 1.5 : 0
                    Image {
                        anchors.fill: parent
                        anchors.margins: 2
                        source: panel.expanded ? app.previewUrl(preset.modelData, app.erasing, preset.color) : ""
                        sourceSize: Qt.size(width, height)
                        asynchronous: true
                    }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: app.selectPreset(preset.index)
                    }
                }
            }
        }
    }
}
