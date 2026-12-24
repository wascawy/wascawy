// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import "theme.js" as T

// The pressure curve's scribble pad (Preferences): draw with the pen and
// the stroke's width follows the curve being edited. The scribble is
// kept and redrawn when the curve changes, so one scribble shows each
// edit. Raw pressure comes from PenPad, which reads it as the canvas does.
Column {
    id: pad
    // The curve editor whose curve the strokes use.
    required property var editor
    // Raw pen pressure while the pen is down, else -1 (for the graph's dot).
    readonly property real livePressure: input.down ? input.pressure : -1
    // The pad's width and height.
    property real size: 200
    // For the dialog's tab stops.
    property alias clearControl: clearButton
    // Widest stroke, at full output.
    property real maxWidth: 16
    // The most samples kept; the oldest go first.
    readonly property int maxSamples: 4000

    spacing: 8

    // Samples: {x, y, p (raw), start (a stroke's first)}.
    property var samples: []
    property int sampleCount: 0 // samples.length, for bindings
    property int painted: 0     // samples drawn since the last full redraw
    property bool fullRedraw: true

    function clear() {
        samples = []
        sampleCount = 0
        painted = 0
        fullRedraw = true
        trail.requestPaint()
    }

    Connections {
        target: pad.editor
        function onCurveChanged() {
            pad.fullRedraw = true
            trail.requestPaint()
        }
    }

    Rectangle {
        width: pad.size
        height: pad.size
        color: T.field
        border.color: T.panelBorder
        radius: 4
        clip: true

        Text {
            anchors.centerIn: parent
            width: parent.width - 24
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            visible: pad.sampleCount === 0
            color: T.divider
            font.pixelSize: 13
            //: Shown in the empty scribble pad beside the pressure curve.
            text: qsTr("Draw here with your pen to try the curve")
        }

        Canvas {
            id: trail
            anchors.fill: parent
            onPaint: {
                const ctx = getContext("2d")
                let from = pad.painted
                if (pad.fullRedraw) {
                    ctx.reset()
                    from = 0
                    pad.fullRedraw = false
                }
                ctx.strokeStyle = T.text
                ctx.lineCap = "round"
                const s = pad.samples
                for (let i = Math.max(from, 1); i < s.length; ++i) {
                    if (s[i].start)
                        continue
                    const a = s[i - 1], b = s[i]
                    ctx.lineWidth = Math.max(0.5, pad.maxWidth * pad.editor.mapped((a.p + b.p) / 2))
                    ctx.beginPath()
                    ctx.moveTo(a.x, a.y)
                    ctx.lineTo(b.x, b.y)
                    ctx.stroke()
                }
                pad.painted = s.length
            }
        }

        PenPad {
            id: input
            anchors.fill: parent
            onSample: (x, y, p, phase) => {
                // A release often reports pressure 0: not part of the stroke.
                if (phase === 2)
                    return
                const s = pad.samples
                s.push({x: x, y: y, p: p, start: phase === 0})
                if (s.length > pad.maxSamples) {
                    s.splice(0, s.length - pad.maxSamples)
                    s[0].start = true
                    pad.fullRedraw = true
                }
                pad.sampleCount = s.length
                trail.requestPaint()
            }
        }
    }

    KTextButton {
        id: clearButton
        enabled: pad.sampleCount > 0
        //: Button under the pressure curve's scribble pad: wipes it.
        text: qsTr("Clear")
        onClicked: pad.clear()
    }
}
