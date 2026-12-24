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
    // `pressureCurve`: the curve's points, flat x, y pairs (made valid; the
    // straight line is [0, 0, 1, 1]).
    signal accepted(int cursorStyle, int smoothing, bool scaleBrush, string language, var pressureCurve)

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

    // Opens with the current settings; `curve` is the pressure curve's
    // points ([] or left out: the straight line).
    function show(cursor, smooth, scale, lang, curve) {
        cursorStyle = cursor
        smoothing = smooth
        scaleBrush = scale
        language = lang
        curveEditor.selected = -1
        curveEditor.setPoints(curve || [])
        open()
        sidebar.forceActiveFocus()
    }
    function accept() {
        close()
        accepted(cursorStyle, smoothing, scaleBrush, language, Array.from(curveEditor.points))
    }

    // Keys. Return is OK, Escape Cancel (closePolicy). Window shortcuts
    // don't reach the canvas while this modal dialog is open.
    Shortcut {
        sequences: ["Return", "Enter"]
        enabled: dialog.opened
        onActivated: dialog.accept()
    }
    // Tab and Shift+Tab are handled here, not by Qt's focus chain, which on
    // macOS (keyboard navigation off, the default) reaches only text fields
    // and lists. The stops: the sidebar, each row of choices (arrows pick
    // within it, like a radio group) and the curve graph, which are
    // list-like; and the buttons only where the system tabs to all
    // controls (Linux; macOS with keyboard navigation on).
    function tabStops() {
        const s = [sidebar]
        if (page === 0)
            s.push(cursorRow, smoothingRow, scaleRow)
        else if (page === 1)
            s.push(curveEditor.graph, curveEditor.removeControl, testPad.clearControl, presetRow)
        else
            s.push(languageRow)
        s.push(resetButton, cancelButton, okButton)
        const all = Application.styleHints.tabFocusBehavior === Qt.TabFocusAllControls
        return s.filter(i => i.visible && i.enabled && (all || i.listLike === true))
    }
    // Moves focus `by` stops on from `focused` (the window's focus item).
    function stepFocus(by, focused) {
        const stops = tabStops()
        let at = -1
        for (let f = focused; f && at < 0; f = f.parent)
            at = stops.indexOf(f)
        const next = stops[at < 0 ? (by > 0 ? 0 : stops.length - 1) : (at + by + stops.length) % stops.length]
        next.forceActiveFocus(Qt.TabFocusReason)
        // Scrolled into view if the page scrolls.
        if (pages.contains(pages.mapFromItem(next, 0, 0))) {
            const y = next.mapToItem(pages, 0, 0).y
            if (y < scroller.contentY)
                scroller.contentY = y
            else if (y + next.height > scroller.contentY + scroller.height)
                scroller.contentY = Math.min(y + next.height - scroller.height, pages.height - scroller.height)
        }
    }
    function stepPage(by) {
        page = (page + by + pageNames.length) % pageNames.length
    }
    // Tab, and the page keys: Control+Tab / Control+Shift+Tab (Ctrl on
    // Linux; macOS's Control arrives as Meta), Cmd+} / Cmd+{ on macOS, and
    // Ctrl+PgDown / Ctrl+PgUp.
    function handleKey(event, focused) {
        const mods = event.modifiers
        const ctrlOrMeta = mods & (Qt.ControlModifier | Qt.MetaModifier)
        const back = event.key === Qt.Key_Backtab || (mods & Qt.ShiftModifier)
        if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab) {
            if (ctrlOrMeta)
                stepPage(back ? -1 : 1)
            else
                stepFocus(back ? -1 : 1, focused)
        } else if (mods & Qt.ControlModifier && (event.key === Qt.Key_BraceRight || event.key === Qt.Key_PageDown)) {
            stepPage(1)
        } else if (mods & Qt.ControlModifier && (event.key === Qt.Key_BraceLeft || event.key === Qt.Key_PageUp)) {
            stepPage(-1)
        } else {
            return
        }
        event.accepted = true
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
    // One of a ChoiceRow's choices, like a radio button.
    component Choice: Rectangle {
        id: choice
        property string label
        property bool chosen
        readonly property bool isChoice: true
        signal clicked()
        // Wider for a longer label (translations, language names).
        width: Math.max(92, choiceText.implicitWidth + 16)
        height: 26
        radius: 4
        color: chosen ? T.selectedFill : T.button
        border.color: chosen ? T.accent : T.buttonBorder
        // The focus ring: the chosen one while its row has focus.
        border.width: chosen && parent && parent.activeFocus ? 2 : 1
        Accessible.role: Accessible.RadioButton
        Accessible.name: choice.label
        Accessible.checked: choice.chosen
        Text { id: choiceText; anchors.centerIn: parent; text: choice.label; font.pixelSize: 13; color: T.text }
        MouseArea {
            anchors.fill: parent
            onClicked: {
                choice.parent.forceActiveFocus(Qt.MouseFocusReason)
                choice.clicked()
            }
        }
    }
    // A row of choices, one tab stop: Left and Right (Home, End) pick the
    // neighbouring choice, as in a radio group.
    component ChoiceRow: Row {
        id: choiceRow
        readonly property bool listLike: true
        spacing: 6
        Accessible.role: Accessible.Grouping
        function pick(to) {
            const cs = Array.from(choiceRow.children).filter(c => c.isChoice === true && c.visible)
            if (cs.length === 0)
                return
            const at = cs.findIndex(c => c.chosen)
            const i = to === "first" ? 0 : to === "last" ? cs.length - 1
                    : at < 0 ? (to > 0 ? 0 : cs.length - 1) : Math.min(Math.max(at + to, 0), cs.length - 1)
            cs[i].clicked()
        }
        Keys.onLeftPressed: choiceRow.pick(-1)
        Keys.onRightPressed: choiceRow.pick(1)
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Home)
                choiceRow.pick("first")
            else if (event.key === Qt.Key_End)
                choiceRow.pick("last")
            else
                return
            event.accepted = true
        }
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
        border.color: activeFocus ? (primary ? T.text : T.accent) : primary ? Qt.darker(T.accent, 1.2) : T.buttonBorder
        border.width: activeFocus ? 2 : 1
        Accessible.role: Accessible.Button
        Accessible.name: button.label
        Keys.onSpacePressed: button.clicked()
        Text { id: buttonText; anchors.centerIn: parent; text: button.label; font.pixelSize: 13; color: button.primary ? "white" : T.text }
        MouseArea { id: area; anchors.fill: parent; onClicked: button.clicked() }
    }

    contentItem: Column {
        spacing: 12
        // Keys the focused item leaves come here (Tab: see tabStops).
        Keys.onPressed: (event) => dialog.handleKey(event, Window.activeFocusItem)
        Text { id: titleText; text: qsTr("Preferences"); font.pixelSize: 17; font.bold: true; color: T.text; bottomPadding: 4 }
        Row {
            spacing: 16
            // Up and Down (Home, End) pick pages while it has focus.
            Column {
                id: sidebar
                // As wide as the longest page name (translations), at least 130.
                width: Math.max(130, nameWidths.width + 24)
                spacing: 4
                readonly property bool listLike: true
                Accessible.role: Accessible.PageTabList
                Keys.onUpPressed: dialog.page = Math.max(dialog.page - 1, 0)
                Keys.onDownPressed: dialog.page = Math.min(dialog.page + 1, dialog.pageNames.length - 1)
                Keys.onPressed: (event) => {
                    if (event.key === Qt.Key_Home)
                        dialog.page = 0
                    else if (event.key === Qt.Key_End)
                        dialog.page = dialog.pageNames.length - 1
                    else
                        return
                    event.accepted = true
                }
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
                        border.width: chosen && sidebar.activeFocus ? 2 : 1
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
                        MouseArea {
                            id: pageArea
                            anchors.fill: parent
                            onClicked: {
                                dialog.page = pageItem.index
                                sidebar.forceActiveFocus(Qt.MouseFocusReason)
                            }
                        }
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
                        ChoiceRow {
                            id: cursorRow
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
                        ChoiceRow {
                            id: smoothingRow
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
                        ChoiceRow {
                            id: scaleRow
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
                            text: qsTr("Pressure from the pen across the x-axis, the pressure strokes get on the y-axis. Drag the points to shape the curve, and try it on the pad.")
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
                        ChoiceRow {
                            id: presetRow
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
                        ChoiceRow {
                            id: languageRow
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
                DialogButton { id: cancelButton; label: qsTr("Cancel"); onClicked: dialog.close() }
                DialogButton {
                    id: okButton
                    label: qsTr("OK")
                    primary: true
                    onClicked: dialog.accept()
                }
            }
        }
    }
}
