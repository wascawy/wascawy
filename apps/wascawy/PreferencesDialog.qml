// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

// Preferences (Cmd+K), with a page per group of settings. Drawing has
// Mischief's (SketchPreferences.nib): the cursor while drawing, freehand
// curve smoothing, and whether the brush width scales with the canvas zoom.
// Pen has the pen pressure curve, Interface the language (both Wascawy's
// own). Mischief's usage-data and splash-screen choices are left out:
// Wascawy has neither. Changes apply on OK; the reset button restores the
// shown page's defaults (Mischief's for Drawing: system cursor, default
// smoothing, no scaling; the straight line; the system's language).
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

    // The page shown: 0 Drawing, 1 Pen, 2 Interface (kept between openings).
    property int page: 0
    readonly property var pageNames: [qsTr("Drawing"), qsTr("Pen"), qsTr("Interface")]
    readonly property var resetLabels: [
        //: Preferences button: restores the Drawing page's defaults.
        qsTr("Reset Drawing Settings"),
        //: Preferences button: restores the Pen page's defaults.
        qsTr("Reset Pen Settings"),
        //: Preferences button: restores the Interface page's defaults.
        qsTr("Reset Interface Settings")
    ]
    function resetPage(i) {
        if (i === 0) {
            cursorStyle = 3
            smoothing = 0
            scaleBrush = false
        } else if (i === 1) {
            curveEditor.selected = -1
            curveEditor.setPoints([])
        } else {
            language = ""
        }
    }
    onPageChanged: scroller.contentY = 0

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
        spacing: 12
        Text { id: titleText; text: qsTr("Preferences"); font.pixelSize: 17; font.bold: true; color: T.text; bottomPadding: 4 }
        Row {
            spacing: 16
            Column {
                id: sidebar
                // As wide as the longest page name (translations), at least 130.
                width: Math.max(130, nameWidths.width + 24)
                spacing: 4
                Column {
                    id: nameWidths
                    visible: false
                    Repeater {
                        model: dialog.pageNames
                        Text { required property string modelData; text: modelData; font.pixelSize: 13 }
                    }
                }
                Repeater {
                    model: dialog.pageNames
                    Rectangle {
                        id: pageItem
                        required property int index
                        required property string modelData
                        readonly property bool chosen: dialog.page === pageItem.index
                        width: sidebar.width
                        height: 30
                        radius: 4
                        color: chosen ? T.selectedFill : pageArea.pressed ? T.tab : "transparent"
                        border.color: chosen ? T.accent : "transparent"
                        Accessible.role: Accessible.PageTab
                        Accessible.name: pageItem.modelData
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            x: 12
                            text: pageItem.modelData
                            font.pixelSize: 13
                            font.bold: pageItem.chosen
                            color: T.text
                        }
                        MouseArea { id: pageArea; anchors.fill: parent; onClicked: dialog.page = pageItem.index }
                    }
                }
            }
            Rectangle { width: 1; height: scroller.height; color: T.divider }
            // The page scrolls when the window is too short for it
            // (Sidecar, small tablets); the title and buttons stay in view.
            Flickable {
                id: scroller
                readonly property real room: (dialog.parent ? dialog.parent.height : 600) - 24 - dialog.topPadding
                                             - dialog.bottomPadding - titleText.height - buttonsItem.height - 6 - 3 * 12
                readonly property bool scrolls: pages.height > height + 0.5
                width: pages.width + (scrolls ? 12 : 0)
                // As tall as the tallest page, so switching pages doesn't
                // resize the dialog.
                height: Math.min(pages.height, Math.max(120, room))
                contentWidth: pages.width
                contentHeight: pages.height
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                interactive: scrolls
                ScrollBar.vertical: ScrollBar { policy: scroller.scrolls ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }
                Item {
                    id: pages
                    width: Math.max(drawingPage.width, penPage.width, interfacePage.width)
                    height: Math.max(drawingPage.height, penPage.height, interfacePage.height)

                    Column {
                        id: drawingPage
                        visible: dialog.page === 0
                        spacing: 10
                        Heading { text: qsTr("Cursor") }
                        Row {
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
                    }

                    Column {
                        id: penPage
                        visible: dialog.page === 1
                        spacing: 10
                        Heading { text: qsTr("Pressure curve") }
                        Text {
                            width: pressureRow.width
                            wrapMode: Text.Wrap
                            font.pixelSize: 12
                            color: T.text
                            //: Under the "Pressure curve" heading in Preferences.
                            text: qsTr("Pressure from the pen runs across, the pressure strokes get runs up. Drag the points to shape the curve, and try it on the pad.")
                        }
                        Row {
                            id: pressureRow
                            spacing: 12
                            PressureCurveEditor {
                                id: curveEditor
                                size: 260
                                livePressure: testPad.livePressure
                            }
                            PressureTestPad {
                                id: testPad
                                size: 260
                                editor: curveEditor
                            }
                        }
                        Heading { text: qsTr("Presets"); topPadding: 6 }
                        Row {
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
                    }

                    Column {
                        id: interfacePage
                        visible: dialog.page === 2
                        spacing: 10
                        Heading { text: qsTr("Language") }
                        Row {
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
                    }
                }
            }
        }
        Item { width: 1; height: 6 }
        Item {
            id: buttonsItem
            // As wide as the sidebar and pages, and the buttons.
            width: Math.max(sidebar.width + 33 + scroller.width, resetButton.width + buttonRow.width + 24)
            height: 28
            DialogButton {
                id: resetButton
                label: dialog.resetLabels[dialog.page]
                onClicked: dialog.resetPage(dialog.page)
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
