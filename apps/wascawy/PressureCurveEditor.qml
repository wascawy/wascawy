// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import "theme.js" as T
import "numbers.js" as N

// The pen pressure curve editor (Preferences; docs/pressure-curves.md):
// pressure in across, pressure out up. The curve can only rise: points
// stay between their neighbours, and the engine's monotone spline joins
// them. Click or tap an empty spot to add a point; click or tap a point
// to select it, then Remove Point (or Delete, Backspace, or double-click
// it) removes it. The end points stay at pressure 0 and 1 and only move
// up and down. Dragging stops at the graph's edges.
//
// Keys, with the graph focused: Space and Shift+Space select the next and
// previous point, the arrows move it by 1 % (Shift: 10 %), Insert or +
// adds a point after it, Delete or Backspace removes it.
Column {
    id: editor
    // Control points, flat x0, y0, x1, y1, ... (valid: see PressureCurve).
    property var points: [0, 0, 1, 1]
    // Raw pen pressure to mark on the curve, or -1 for none.
    property real livePressure: -1
    // The selected point's index, or -1.
    property int selected: -1
    // The graph's width and height.
    property real size: 200
    // For the dialog's tab stops: the graph (list-like: always one) and
    // the Remove Point button.
    readonly property Item graph: plot
    property alias removeControl: removeButton
    readonly property int count: points.length / 2
    // The curve's output at 129 evenly spaced pressures, as the canvas
    // maps them.
    readonly property var curve: PressureCurve.samples(points, 129)
    readonly property int maxPoints: 8
    readonly property real minGap: 0.01

    spacing: 8

    // Pressure p (0..1) through the curve.
    function mapped(p) {
        const c = curve, f = Math.min(Math.max(p, 0), 1) * (c.length - 1)
        const k = Math.min(Math.floor(f), c.length - 2)
        return c[k] + (c[k + 1] - c[k]) * (f - k)
    }
    function px(i) { return points[2 * i] }
    function py(i) { return points[2 * i + 1] }
    function setPoints(p) {
        points = PressureCurve.normalized(p)
        if (selected >= count)
            selected = -1
    }
    function removeSelected() {
        if (selected <= 0 || selected >= count - 1)
            return
        const p = points.slice()
        p.splice(2 * selected, 2)
        selected = -1
        setPoints(p)
    }
    // The point at graph position (gx, gy) within `radius` pixels, or -1.
    function pointAt(gx, gy, radius) {
        let best = -1, bestD = radius * radius
        for (let i = 0; i < count; ++i) {
            const dx = plot.toX(px(i)) - gx, dy = plot.toY(py(i)) - gy
            const d = dx * dx + dy * dy
            if (d <= bestD) {
                best = i
                bestD = d
            }
        }
        return best
    }
    // Moves point i towards (x, y), kept between its neighbours.
    function moveTo(i, x, y) {
        const p = points.slice()
        const last = count - 1
        if (i > 0 && i < last)
            p[2 * i] = Math.min(Math.max(x, px(i - 1) + minGap), px(i + 1) - minGap)
        const lo = i > 0 ? py(i - 1) : 0
        const hi = i < last ? py(i + 1) : 1
        p[2 * i + 1] = Math.min(Math.max(y, lo), hi)
        points = p // already valid; normalized on release
    }
    // Selects the point `by` places on from the selected one, wrapping.
    function selectNext(by) {
        selected = selected < 0 ? (by > 0 ? 0 : count - 1) : (selected + by + count) % count
    }
    // Moves the selected point by (dx, dy); selects the first if none is.
    function nudge(dx, dy) {
        if (selected < 0) {
            selected = 0
            return
        }
        moveTo(selected, px(selected) + dx, py(selected) + dy)
        setPoints(points)
    }
    // Adds a point on the curve halfway from the selected point to the
    // next one (or from the previous one, for the last), and selects it.
    function addAfterSelected() {
        const i = Math.min(Math.max(selected, 0), count - 2)
        const x = (px(i) + px(i + 1)) / 2
        const added = addAt(x, mapped(x))
        if (added >= 0) {
            setPoints(points)
            selected = added
        }
    }
    // Adds a point at (x, y) if there's room, returning its index or -1.
    function addAt(x, y) {
        if (count >= maxPoints)
            return -1
        let i = 1
        while (i < count && px(i) < x)
            ++i
        if (x - px(i - 1) < minGap || px(i) - x < minGap)
            return -1
        const p = points.slice()
        p.splice(2 * i, 0, x, Math.min(Math.max(y, py(i - 1)), py(i)))
        points = p
        return i
    }

    Rectangle {
        id: plot
        // The plot's square, inset so points on the edges show whole.
        readonly property real inset: 10
        readonly property real side: width - 2 * inset
        function toX(x) { return inset + x * side }
        function toY(y) { return inset + (1 - y) * side }
        function fromX(gx) { return Math.min(Math.max((gx - inset) / side, 0), 1) }
        function fromY(gy) { return Math.min(Math.max(1 - (gy - inset) / side, 0), 1) }

        width: editor.size
        height: editor.size
        color: T.field
        border.color: activeFocus ? T.accent : T.panelBorder
        radius: 4
        readonly property bool listLike: true
        Accessible.role: Accessible.Graphic
        //: Accessible name of the pressure curve graph in Preferences.
        Accessible.name: qsTr("Pressure curve")

        //: Accessible description of the pressure curve graph: its keys.
        Accessible.description: qsTr("Space selects the next point. Arrow keys move the selected point, Insert adds a point. Delete removes the selected point.")
        Keys.onPressed: (event) => {
            const step = event.modifiers & Qt.ShiftModifier ? 0.1 : 0.01
            switch (event.key) {
            case Qt.Key_Delete:
            case Qt.Key_Backspace:
                editor.removeSelected()
                break
            case Qt.Key_Space:
                editor.selectNext(event.modifiers & Qt.ShiftModifier ? -1 : 1)
                break
            case Qt.Key_Left: editor.nudge(-step, 0); break
            case Qt.Key_Right: editor.nudge(step, 0); break
            case Qt.Key_Up: editor.nudge(0, step); break
            case Qt.Key_Down: editor.nudge(0, -step); break
            case Qt.Key_Insert:
            case Qt.Key_Plus:
            case Qt.Key_Equal:
                editor.addAfterSelected()
                break
            default:
                return
            }
            event.accepted = true
        }

        Canvas {
            id: canvas
            anchors.fill: parent
            readonly property var curve: editor.curve
            onCurveChanged: requestPaint()
            Connections {
                target: editor
                function onSelectedChanged() { canvas.requestPaint() }
                function onLivePressureChanged() { canvas.requestPaint() }
            }
            onPaint: {
                const ctx = getContext("2d")
                ctx.reset()
                const s = plot.side, o = plot.inset
                // Grid in quarters, and the straight line for comparison.
                ctx.strokeStyle = T.divider
                ctx.lineWidth = 1
                ctx.beginPath()
                for (let k = 0; k <= 4; ++k) {
                    const v = Math.round(o + k * s / 4) + 0.5
                    ctx.moveTo(v, o); ctx.lineTo(v, o + s)
                    ctx.moveTo(o, v); ctx.lineTo(o + s, v)
                }
                ctx.stroke()
                ctx.setLineDash([3, 3])
                ctx.beginPath()
                ctx.moveTo(plot.toX(0), plot.toY(0))
                ctx.lineTo(plot.toX(1), plot.toY(1))
                ctx.stroke()
                ctx.setLineDash([])
                // The curve.
                ctx.strokeStyle = T.text
                ctx.lineWidth = 2
                ctx.beginPath()
                for (let k = 0; k < curve.length; ++k) {
                    const x = plot.toX(k / (curve.length - 1)), y = plot.toY(curve[k])
                    if (k === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y)
                }
                ctx.stroke()
                // Control points: the selected one filled.
                for (let i = 0; i < editor.count; ++i) {
                    ctx.beginPath()
                    ctx.arc(plot.toX(editor.px(i)), plot.toY(editor.py(i)), 6, 0, 2 * Math.PI)
                    ctx.fillStyle = i === editor.selected ? T.accent : T.field
                    ctx.fill()
                    ctx.strokeStyle = T.accent
                    ctx.lineWidth = 2
                    ctx.stroke()
                }
                // The pen's pressure now, on the curve.
                if (editor.livePressure >= 0) {
                    const p = Math.min(editor.livePressure, 1)
                    ctx.beginPath()
                    ctx.arc(plot.toX(p), plot.toY(editor.mapped(p)), 4, 0, 2 * Math.PI)
                    ctx.fillStyle = "#d9534f"
                    ctx.fill()
                }
            }
        }

        MouseArea {
            id: area
            anchors.fill: parent
            // Generous for fingers.
            readonly property real hitRadius: 14
            property int dragging: -1
            // Drags move points; they don't scroll the dialog.
            preventStealing: true
            onPressed: (mouse) => {
                plot.forceActiveFocus()
                let i = editor.pointAt(mouse.x, mouse.y, hitRadius)
                if (i < 0)
                    i = editor.addAt(plot.fromX(mouse.x), plot.fromY(mouse.y))
                editor.selected = i
                dragging = i
            }
            onPositionChanged: (mouse) => {
                if (dragging >= 0)
                    editor.moveTo(dragging, plot.fromX(mouse.x), plot.fromY(mouse.y))
            }
            onReleased: {
                dragging = -1
                editor.setPoints(editor.points)
            }
            onCanceled: {
                dragging = -1
                editor.setPoints(editor.points)
            }
            onDoubleClicked: (mouse) => {
                const i = editor.pointAt(mouse.x, mouse.y, hitRadius)
                if (i > 0 && i < editor.count - 1) {
                    editor.selected = i
                    editor.removeSelected()
                }
            }
        }
    }

    Row {
        spacing: 8
        KTextButton {
            id: removeButton
            enabled: editor.selected > 0 && editor.selected < editor.count - 1
            //: Button under the pressure curve graph: removes the selected point.
            text: qsTr("Remove Point")
            onClicked: editor.removeSelected()
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: plot.width - removeButton.width - 8
            elide: Text.ElideRight
            font.pixelSize: 12
            color: T.text
            //: The selected point of the pressure curve: pen pressure in,
            //: and the pressure strokes get, as percentages.
            text: editor.selected < 0 ? "" : qsTr("%1 % → %2 %")
                  .arg(N.text(editor.px(editor.selected) * 100, 0, true))
                  .arg(N.text(editor.py(editor.selected) * 100, 0, true))
        }
    }
}
