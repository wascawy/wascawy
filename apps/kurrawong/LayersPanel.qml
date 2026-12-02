import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T
import "icons.js" as Icons

// Layers and pins (saved views). Compact form: two buttons that open it.
KPanel {
    id: panel
    required property var canvas
    property int tab: 0
    property int selectedPin: 0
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
            icon: Icons.pin; tip: "Pins"
            onClicked: { panel.tab = 1; panel.expanded = true }
        }
        KButton {
            anchors.horizontalCenter: parent.horizontalCenter
            icon: Icons.layers; tip: "Layers"
            onClicked: { panel.tab = 0; panel.expanded = true }
        }
    }

    // ---- Full ----
    Column {
        visible: panel.expanded
        width: 330
        Row {
            Tab { active: panel.tab === 0; icon: Icons.layers; label: "Layers"; onClicked: panel.tab = 0 }
            Tab { active: panel.tab === 1; icon: Icons.pin; label: "Pins"; onClicked: panel.tab = 1 }
        }

        // Layers
        Column {
            visible: panel.tab === 0
            Row {
                leftPadding: 6
                Bar { icon: Icons.plus; tip: "New layer"; onClicked: canvas.addLayer() }
                // Layer tools: drag on the canvas (they pivot on its centre).
                Bar { icon: Icons.fit; tip: "Scale layer: drag up or down"; checked: canvas.mode === 4; onClicked: canvas.mode = 4 }
                Bar { icon: Icons.pan; tip: "Move layer: drag, or arrow keys"; checked: canvas.mode === 5; onClicked: canvas.mode = 5 }
                Bar { icon: Icons.rotate; tip: "Rotate layer: drag around the centre"; checked: canvas.mode === 6; onClicked: canvas.mode = 6 }
                Bar {
                    icon: Icons.mergeDown; tip: "Merge down"
                    // Not on the bottom layer (the list runs top to bottom).
                    enabled: canvas.layers.length > 1
                             && canvas.layers[canvas.layers.length - 1].index !== canvas.activeLayer
                    onClicked: canvas.mergeActiveLayerDown()
                }
                Bar { icon: Icons.clearLayer; tip: "Clear layer"; onClicked: canvas.clearActiveLayer() }
                Bar { icon: Icons.trash; tip: "Delete layer"; onClicked: canvas.deleteActiveLayer() }
            }
            Divider {}
            Column {
                padding: 14
                spacing: 6
                Item {
                    width: 302
                    height: 28
                    Text { text: "Opacity:"; font.pixelSize: panel.fontSize; color: T.text; anchors.verticalCenter: parent.verticalCenter }
                    KField {
                        anchors.right: parent.right
                        text: panel.activeInfo ? Math.round(panel.activeInfo.opacity * 100) + "%" : ""
                        onCommitted: v => {
                            const n = parseFloat(v)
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
                        tip: row.modelData.visible ? "Hide layer" : "Show layer"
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
                Text { x: 88; anchors.verticalCenter: parent.verticalCenter; text: "Paper"; font.pixelSize: panel.fontSize; color: T.text }
            }
            Divider {}
            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                KButton { width: 36; height: 30; iconSize: 20; icon: Icons.up; tip: "Move layer up"; onClicked: canvas.moveActiveLayer(true) }
                KButton { width: 36; height: 30; iconSize: 20; icon: Icons.down; tip: "Move layer down"; onClicked: canvas.moveActiveLayer(false) }
            }
        }

        // Pins
        Column {
            visible: panel.tab === 1
            readonly property int count: canvas.pins.length
            Row {
                leftPadding: 6
                Bar { icon: Icons.plus; tip: "Pin this view"; onClicked: { canvas.addPin(); panel.selectedPin = canvas.pins.length - 1 } }
                Bar {
                    icon: Icons.trash; tip: "Delete pin"
                    enabled: canvas.pins.length > 0
                    onClicked: { canvas.removePin(panel.selectedPin); panel.selectedPin = Math.max(0, panel.selectedPin - 1) }
                }
                Bar { icon: Icons.goToPin; tip: "Go to pin"; enabled: canvas.pins.length > 0; onClicked: canvas.goToPin(panel.selectedPin) }
                Bar { icon: Icons.first; tip: "First pin"; enabled: canvas.pins.length > 0; onClicked: { panel.selectedPin = 0; canvas.goToPin(0) } }
                Bar {
                    icon: Icons.prev; tip: "Previous pin"; enabled: canvas.pins.length > 0
                    onClicked: { panel.selectedPin = Math.max(0, panel.selectedPin - 1); canvas.goToPin(panel.selectedPin) }
                }
                Bar {
                    icon: Icons.next; tip: "Next pin"; enabled: canvas.pins.length > 0
                    onClicked: { panel.selectedPin = Math.min(canvas.pins.length - 1, panel.selectedPin + 1); canvas.goToPin(panel.selectedPin) }
                }
                Bar {
                    icon: Icons.last; tip: "Last pin"; enabled: canvas.pins.length > 0
                    onClicked: { panel.selectedPin = canvas.pins.length - 1; canvas.goToPin(panel.selectedPin) }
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
                    color: index === panel.selectedPin ? T.selectedFill : T.panel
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
                        onClicked: panel.selectedPin = pinRow.index
                        onDoubleClicked: canvas.goToPin(pinRow.index)
                    }
                }
            }
        }
    }
}
