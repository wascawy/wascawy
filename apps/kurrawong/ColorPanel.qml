import QtQuick
import QtQuick.Shapes
import "theme.js" as T
import "icons.js" as Icons

// Colour: compact saturation/value square and hue bar, or a hue ring with
// RGB and hex fields; plus a palette of saved swatches.
KPanel {
    id: panel
    required property var app
    property real hue: 0
    property real sat: 0
    property real val: 0
    property bool showSwatches: false

    function clamp01(v) { return Math.max(0, Math.min(1, v)) }
    function commit() { app.penColor = Qt.hsva(hue, sat, val, 1) }
    function syncFrom(c) {
        // Keep the hue (and saturation) when the colour is grey or black.
        if (Qt.colorEqual(c, Qt.hsva(hue, sat, val, 1)))
            return
        if (c.hsvHue >= 0)
            hue = c.hsvHue
        if (c.hsvValue > 0)
            sat = c.hsvSaturation
        val = c.hsvValue
    }
    function hex(c) {
        const h = v => ("0" + Math.round(v * 255).toString(16)).slice(-2)
        return (h(c.r) + h(c.g) + h(c.b)).toUpperCase()
    }
    Connections {
        target: panel.app
        function onPenColorChanged() { panel.syncFrom(panel.app.penColor) }
    }
    Component.onCompleted: syncFrom(app.penColor)

    component SvSquare: Item {
        id: sq
        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop { position: 0; color: "white" }
                GradientStop { position: 1; color: Qt.hsva(panel.hue, 1, 1, 1) }
            }
        }
        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                GradientStop { position: 0; color: "#00000000" }
                GradientStop { position: 1; color: "black" }
            }
        }
        Rectangle {
            width: 12; height: 12; radius: 6
            color: "transparent"
            border.color: panel.val > 0.55 && panel.sat < 0.5 ? "black" : "white"
            border.width: 1.5
            x: panel.sat * sq.width - 6
            y: (1 - panel.val) * sq.height - 6
        }
        MouseArea {
            anchors.fill: parent
            preventStealing: true
            function pick(m) {
                panel.sat = panel.clamp01(m.x / width)
                panel.val = panel.clamp01(1 - m.y / height)
                panel.commit()
            }
            onPressed: m => pick(m)
            onPositionChanged: m => pick(m)
        }
    }
    component Field: Row {
        id: fr
        property string label
        property alias text: f.text
        signal committed(string v)
        spacing: 10
        Text { text: fr.label; font.pixelSize: 17; color: T.text; width: 16; horizontalAlignment: Text.AlignRight; anchors.verticalCenter: parent.verticalCenter }
        KField { id: f; implicitWidth: 56; onCommitted: v => fr.committed(v) }
    }
    component Swatches: Grid {
        id: grid
        property real cell: 34
        columns: 8
        spacing: 0
        Repeater {
            model: panel.app.swatches
            delegate: Rectangle {
                required property string modelData
                required property int index
                width: grid.cell
                height: grid.cell * 0.82
                color: modelData !== "" ? modelData : "#a9a6a1"
                border.color: "#8b8984"
                MouseArea {
                    anchors.fill: parent
                    acceptedButtons: Qt.LeftButton | Qt.RightButton
                    onClicked: m => {
                        if (m.button === Qt.RightButton)
                            panel.app.setSwatch(index, "")
                        else if (modelData === "")
                            panel.app.setSwatch(index, panel.app.penColor.toString())
                        else
                            panel.app.penColor = modelData
                    }
                    onPressAndHold: panel.app.setSwatch(index, "")
                }
            }
        }
    }

    // ---- Compact ----
    Column {
        visible: !panel.expanded
        width: 142
        SvSquare { width: 142; height: 142 }
        Item {
            width: 142
            height: 16
            Rectangle {
                anchors.fill: parent
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop { position: 0 / 6; color: "#ff0000" }
                    GradientStop { position: 1 / 6; color: "#ffff00" }
                    GradientStop { position: 2 / 6; color: "#00ff00" }
                    GradientStop { position: 3 / 6; color: "#00ffff" }
                    GradientStop { position: 4 / 6; color: "#0000ff" }
                    GradientStop { position: 5 / 6; color: "#ff00ff" }
                    GradientStop { position: 1; color: "#ff0000" }
                }
            }
            Rectangle {
                x: panel.hue * parent.width - 3
                width: 6; height: parent.height
                color: "transparent"; border.color: "white"; border.width: 2
            }
            MouseArea {
                anchors.fill: parent
                preventStealing: true
                function pick(m) { panel.hue = panel.clamp01(m.x / width); panel.commit() }
                onPressed: m => pick(m)
                onPositionChanged: m => pick(m)
            }
        }
        Item {
            width: 142
            height: 60
            Rectangle {
                anchors.centerIn: parent
                width: 106; height: 36
                color: panel.app.penColor
                border.color: "#8b8984"
            }
        }
        Swatches { visible: panel.showSwatches; cell: 142 / 8 }
        Rectangle { width: 142; height: 1; color: T.divider }
        Item {
            width: 142
            height: 26
            KIcon {
                anchors.centerIn: parent
                path: panel.showSwatches ? Icons.up : Icons.down
                width: 20; height: 20; lineWidth: 1.8
            }
            MouseArea { anchors.fill: parent; onClicked: panel.showSwatches = !panel.showSwatches }
        }
    }

    // ---- Full ----
    Column {
        visible: panel.expanded
        width: 372
        Row {
            padding: 14
            spacing: 18
            Item {
                id: wheel
                readonly property real outer: 110
                readonly property real inner: 94
                width: outer * 2
                height: outer * 2
                Shape {
                    anchors.fill: parent
                    preferredRendererType: Shape.CurveRenderer
                    ShapePath {
                        strokeColor: "transparent"
                        fillRule: ShapePath.OddEvenFill
                        fillGradient: ConicalGradient {
                            centerX: wheel.outer
                            centerY: wheel.outer
                            angle: 0
                            GradientStop { position: 0 / 6; color: "#ff0000" }
                            GradientStop { position: 1 / 6; color: "#ffff00" }
                            GradientStop { position: 2 / 6; color: "#00ff00" }
                            GradientStop { position: 3 / 6; color: "#00ffff" }
                            GradientStop { position: 4 / 6; color: "#0000ff" }
                            GradientStop { position: 5 / 6; color: "#ff00ff" }
                            GradientStop { position: 1; color: "#ff0000" }
                        }
                        PathSvg {
                            readonly property real o: wheel.outer
                            readonly property real i: wheel.inner
                            path: `M ${2 * o} ${o} A ${o} ${o} 0 1 1 0 ${o} A ${o} ${o} 0 1 1 ${2 * o} ${o} Z `
                                  + `M ${o + i} ${o} A ${i} ${i} 0 1 1 ${o - i} ${o} A ${i} ${i} 0 1 1 ${o + i} ${o} Z`
                        }
                    }
                }
                Rectangle {
                    readonly property real r: (wheel.outer + wheel.inner) / 2
                    width: 14; height: 14; radius: 7
                    color: Qt.hsva(panel.hue, 1, 1, 1)
                    border.color: "black"; border.width: 1.2
                    x: wheel.outer + r * Math.cos(panel.hue * 2 * Math.PI) - 7
                    y: wheel.outer - r * Math.sin(panel.hue * 2 * Math.PI) - 7
                }
                SvSquare {
                    readonly property real side: wheel.inner * Math.SQRT2 - 8
                    width: side
                    height: side
                    anchors.centerIn: parent
                }
                MouseArea {
                    // The ring only; the square has its own.
                    anchors.fill: parent
                    preventStealing: true
                    z: -1
                    property bool dragging: false
                    function pick(m) {
                        const a = Math.atan2(wheel.outer - m.y, m.x - wheel.outer)
                        panel.hue = (a / (2 * Math.PI) + 1) % 1
                        panel.commit()
                    }
                    onPressed: m => {
                        const d = Math.hypot(m.x - wheel.outer, m.y - wheel.outer)
                        dragging = d >= wheel.inner - 4 && d <= wheel.outer + 4
                        if (dragging) pick(m)
                    }
                    onPositionChanged: m => { if (dragging) pick(m) }
                }
            }
            Column {
                spacing: 12
                Rectangle { width: 106; height: 40; color: panel.app.penColor; border.color: "#8b8984" }
                Field {
                    label: "R"; text: Math.round(panel.app.penColor.r * 255)
                    onCommitted: v => panel.app.penColor = Qt.rgba(Math.min(255, Number(v) || 0) / 255, panel.app.penColor.g, panel.app.penColor.b, 1)
                }
                Field {
                    label: "G"; text: Math.round(panel.app.penColor.g * 255)
                    onCommitted: v => panel.app.penColor = Qt.rgba(panel.app.penColor.r, Math.min(255, Number(v) || 0) / 255, panel.app.penColor.b, 1)
                }
                Field {
                    label: "B"; text: Math.round(panel.app.penColor.b * 255)
                    onCommitted: v => panel.app.penColor = Qt.rgba(panel.app.penColor.r, panel.app.penColor.g, Math.min(255, Number(v) || 0) / 255, 1)
                }
                Row {
                    spacing: 6
                    Text { text: "#"; font.pixelSize: 17; color: T.text; anchors.verticalCenter: parent.verticalCenter }
                    KField {
                        implicitWidth: 90
                        text: panel.hex(panel.app.penColor)
                        onCommitted: v => {
                            const t = v.replace("#", "")
                            if (/^[0-9a-fA-F]{6}$/.test(t))
                                panel.app.penColor = "#" + t
                        }
                    }
                }
            }
        }
        Rectangle { width: 372; height: 1; color: T.divider }
        Rectangle {
            width: 372
            height: 46
            color: T.selectedFill
            Row {
                anchors.verticalCenter: parent.verticalCenter
                x: 14
                spacing: 12
                Rectangle { width: 20; height: 20; radius: 10; color: T.accent; border.color: "#0d6b66"; anchors.verticalCenter: parent.verticalCenter }
                Text { text: "Swatches"; font.pixelSize: 17; color: T.text; anchors.verticalCenter: parent.verticalCenter }
            }
            KButton {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                icon: Icons.trash
                tip: "Clear all swatches"
                onClicked: panel.app.clearSwatches()
            }
        }
        Item {
            width: 372
            height: swatchGrid.height + 24
            Swatches { id: swatchGrid; anchors.centerIn: parent; cell: 38 }
        }
        Text {
            text: "Click an empty swatch to save the colour; right-click to clear."
            font.pixelSize: 12
            color: "#6d6b66"
            leftPadding: 14
            bottomPadding: 10
        }
    }
}
