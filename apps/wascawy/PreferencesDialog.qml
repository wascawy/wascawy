// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

// Preferences (Cmd+K), like Mischief's (SketchPreferences.nib): the cursor
// while drawing, freehand curve smoothing, and whether the brush width
// scales with the canvas zoom. Mischief's usage-data and splash-screen
// choices are left out: Wascawy has neither; the language is Wascawy's
// own. Changes apply on OK; Defaults picks Mischief's defaults (system
// cursor, default smoothing, no scaling) and the system's language.
Popup {
    id: dialog
    // 0 brush size, 1 crosshair, 2 none, 3 system (DocCanvas.cursorStyle).
    property int cursorStyle: 3
    // 0 default, 1 smooth, 2 smoother, 3 smoothest.
    property int smoothing: 0
    property bool scaleBrush: false
    // "" for the system's, else a code from `languages` (Translations).
    property string language: ""
    property var languages: []
    // Pen pressure curve points, flat x, y pairs ([] is the straight line).
    property var pressureCurve: []
    readonly property var pressurePresets: [
        //: Pressure curve preset: pressure unchanged.
        {name: qsTr("Linear"), points: [0, 0, 1, 1]},
        //: Pressure curve preset: a little more output at light pressure.
        {name: qsTr("Soft"), points: [0, 0, 0.25, 0.45, 1, 1]},
        //: Pressure curve preset for a light hand: full output from about
        //: three quarters of the pen's pressure.
        {name: qsTr("Light Touch"), points: [0, 0, 0.3, 0.65, 0.75, 1, 1, 1]},
        //: Pressure curve preset: needs more pressure for the same output.
        {name: qsTr("Firm"), points: [0, 0, 0.5, 0.25, 1, 1]}
    ]
    // Whether two curves have the same points (after PressureCurve.normalized).
    function sameCurve(a, b) {
        const x = PressureCurve.normalized(a), y = PressureCurve.normalized(b)
        if (x.length !== y.length)
            return false
        for (let i = 0; i < x.length; ++i)
            if (Math.abs(x[i] - y[i]) > 1e-4)
                return false
        return true
    }
    signal accepted(int cursorStyle, int smoothing, bool scaleBrush, string language)

    parent: Overlay.overlay
    anchors.centerIn: parent
    modal: true
    focus: true
    padding: 22
    closePolicy: Popup.CloseOnEscape

    // Opens with the current settings.
    function show(cursor, smooth, scale, lang) {
        cursorStyle = cursor
        smoothing = smooth
        scaleBrush = scale
        language = lang
        curveEditor.selected = -1
        curveEditor.setPoints(pressureCurve)
        open()
    }

    background: Rectangle {
        color: T.panel
        radius: 7
        border.color: T.panelBorder
        // The canvas's drawing cursor stays off the dialog.
        HoverHandler { cursorShape: Qt.ArrowCursor }
    }

    component Heading: Text {
        font.pixelSize: 13
        font.bold: true
        color: T.text
    }
    component Choice: Rectangle {
        id: choice
        property string label
        property bool chosen
        signal clicked()
        // Wider for a longer label (translations, language names).
        width: Math.max(92, choiceText.implicitWidth + 16)
        height: 26
        radius: 4
        color: chosen ? T.selectedFill : T.button
        border.color: chosen ? T.accent : T.buttonBorder
        Text { id: choiceText; anchors.centerIn: parent; text: choice.label; font.pixelSize: 13; color: T.text }
        MouseArea { anchors.fill: parent; onClicked: choice.clicked() }
    }
    component DialogButton: Rectangle {
        id: button
        property string label
        property bool primary: false
        signal clicked()
        width: Math.max(90, buttonText.implicitWidth + 24)
        height: 28
        radius: 5
        color: primary ? (area.pressed ? Qt.darker(T.accent, 1.15) : T.accent) : (area.pressed ? T.tab : T.button)
        border.color: primary ? Qt.darker(T.accent, 1.2) : T.buttonBorder
        Text { id: buttonText; anchors.centerIn: parent; text: button.label; font.pixelSize: 13; color: button.primary ? "white" : T.text }
        MouseArea { id: area; anchors.fill: parent; onClicked: button.clicked() }
    }

    contentItem: Column {
        spacing: 10
        Text { text: qsTr("Preferences"); font.pixelSize: 17; font.bold: true; color: T.text; bottomPadding: 4 }
        Heading { text: qsTr("Cursor") }
        Row {
            id: cursorRow
            spacing: 6
            Repeater {
                model: [qsTr("Brush Size"), qsTr("Crosshair"), qsTr("None"), qsTr("System")]
                Choice {
                    id: cursorChoice
                    required property int index
                    required property string modelData
                    label: cursorChoice.modelData
                    chosen: dialog.cursorStyle === cursorChoice.index
                    onClicked: dialog.cursorStyle = cursorChoice.index
                }
            }
        }
        Heading { text: qsTr("Freehand curve smoothing"); topPadding: 6 }
        Row {
            id: smoothingRow
            spacing: 6
            Repeater {
                model: [qsTr("Default"), qsTr("Smooth"), qsTr("Smoother"), qsTr("Smoothest")]
                Choice {
                    id: smoothChoice
                    required property int index
                    required property string modelData
                    label: smoothChoice.modelData
                    chosen: dialog.smoothing === smoothChoice.index
                    onClicked: dialog.smoothing = smoothChoice.index
                }
            }
        }
        Heading { text: qsTr("Scale brush width with canvas zoom"); topPadding: 6 }
        Row {
            spacing: 6
            Choice { label: qsTr("On"); chosen: dialog.scaleBrush; onClicked: dialog.scaleBrush = true }
            Choice { label: qsTr("Off"); chosen: !dialog.scaleBrush; onClicked: dialog.scaleBrush = false }
        }
        Heading { text: qsTr("Pen pressure"); topPadding: 6 }
        Row {
            id: pressureRow
            spacing: 12
            PressureCurveEditor {
                id: curveEditor
                livePressure: probe.down ? probe.pressure : -1
            }
            // TEMPORARY (pressure curve, step 3): what the dialog gets from
            // the pen; becomes the scribble pad in step 5. Not translated on
            // purpose.
            Column {
                spacing: 6
                Rectangle {
                    width: 200
                    height: 200
                    color: T.field
                    border.color: T.panelBorder
                    radius: 4
                    Canvas {
                        id: probeTrail
                        anchors.fill: parent
                        property var dots: []
                        onPaint: {
                            const ctx = getContext("2d")
                            ctx.reset()
                            ctx.fillStyle = T.text
                            for (const d of dots) {
                                ctx.beginPath()
                                ctx.arc(d.x, d.y, 0.5 + 6 * d.p, 0, 2 * Math.PI)
                                ctx.fill()
                            }
                        }
                    }
                    PenPad {
                        id: probe
                        anchors.fill: parent
                        onSample: (x, y, p, phase) => {
                            if (phase === 2)
                                return
                            probeTrail.dots.push({x: x, y: y, p: p})
                            probeTrail.requestPaint()
                        }
                    }
                }
                Text {
                    width: 200
                    wrapMode: Text.Wrap
                    color: T.text
                    font.pixelSize: 11
                    text: "pressure " + probe.pressure.toFixed(3) + " · peak " + probe.peak.toFixed(3) + "\n"
                          + ["no input yet", "tablet events", "mouse + native macOS pen", "mouse or touch (pressure 1)"][probe.source]
                }
                DialogButton {
                    label: "Clear check"
                    onClicked: { probe.resetPeak(); probeTrail.dots = []; probeTrail.requestPaint() }
                }
            }
        }
        Row {
            id: presetRow
            spacing: 6
            Repeater {
                model: dialog.pressurePresets
                Choice {
                    id: presetChoice
                    required property var modelData
                    label: presetChoice.modelData.name
                    chosen: dialog.sameCurve(curveEditor.points, presetChoice.modelData.points)
                    onClicked: {
                        curveEditor.selected = -1
                        curveEditor.setPoints(presetChoice.modelData.points)
                    }
                }
            }
        }
        Heading { text: qsTr("Language"); topPadding: 6 }
        Row {
            id: languageRow
            spacing: 6
            Choice { label: qsTr("System"); chosen: dialog.language === ""; onClicked: dialog.language = "" }
            Repeater {
                model: dialog.languages
                Choice {
                    id: languageChoice
                    required property var modelData
                    label: languageChoice.modelData.name
                    chosen: dialog.language === languageChoice.modelData.code
                    onClicked: dialog.language = languageChoice.modelData.code
                }
            }
        }
        Item { width: 1; height: 6 }
        Item {
            // As wide as the widest row of choices, and the buttons.
            width: Math.max(cursorRow.width, smoothingRow.width, languageRow.width, pressureRow.width, presetRow.width,
                            defaultsButton.width + buttonRow.width + 24)
            height: 28
            DialogButton {
                id: defaultsButton
                label: qsTr("Defaults")
                onClicked: {
                    dialog.cursorStyle = 3
                    dialog.smoothing = 0
                    dialog.scaleBrush = false
                    dialog.language = ""
                    curveEditor.selected = -1
                    curveEditor.setPoints([])
                }
            }
            Row {
                id: buttonRow
                spacing: 8
                anchors.right: parent.right
                DialogButton { label: qsTr("Cancel"); onClicked: dialog.close() }
                DialogButton {
                    label: qsTr("OK")
                    primary: true
                    onClicked: {
                        dialog.close()
                        dialog.accepted(dialog.cursorStyle, dialog.smoothing, dialog.scaleBrush, dialog.language)
                    }
                }
            }
        }
    }
}
