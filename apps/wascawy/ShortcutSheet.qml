// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

// Help ▸ Shortcut Keys: Wascawy's own sheet of keys, grouped like
// Mischief's (docs/re-notes.md, "Menus and shortcuts"). Click outside or
// press Escape to close it.
Popup {
    id: sheet
    property bool macOS: false
    // F10 opens the menu where there's a menu button (see Main.qml).
    property bool menuButton: false
    // Play Back Drawing's key, as its Action has it.
    property string playbackKey: ""
    parent: Overlay.overlay
    anchors.centerIn: parent
    modal: true
    focus: true
    padding: 22
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

    // A key's name as this platform shows it: ⌘ and ⇧ on macOS, else
    // the name Qt's own translations give it ("Strg" in German). The
    // context is a variable so lupdate leaves these to Qt's translations.
    readonly property string qtKeys: "QShortcut"
    function key(name) {
        if (macOS && name === "Ctrl")
            return "⌘"
        if (macOS && name === "Shift")
            return "⇧"
        if (macOS && name === "Alt")
            return "⌥"
        if (macOS && name === "Meta")
            return "⌃"
        return qsTranslate(qtKeys, name)
    }
    // The modifiers, in macOS's order (Meta is Control there, Ctrl Command).
    readonly property var macOsOrder: ["Meta", "Alt", "Shift", "Ctrl"]
    // A key combination such as "Ctrl+Shift+R" as shown here: ⇧⌘R on
    // macOS, Strg+Umschalt+R in German. Other text is shown as it is.
    function keyText(k) {
        const parts = k.split("+")
        const last = parts.pop()
        if (parts.length === 0 || last === "" || !parts.every(m => macOsOrder.indexOf(m) >= 0))
            return k === "Tab" ? key(k) : k
        // macOS's order: ⌃⌥⇧⌘.
        const mods = macOS ? parts.slice().sort((a, b) => macOsOrder.indexOf(a) - macOsOrder.indexOf(b)) : parts
        return mods.map(key).concat([last]).join(macOS ? "" : "+")
    }

    // Each group's keys: [keys, what they do]. The keys are a combination
    // for keyText, or text already made with key().
    readonly property var groups: [
        { title: qsTr("Tools"), keys: [
            ["B", qsTr("Brush")], ["E", qsTr("Eraser")], ["I", qsTr("Color picker")], ["U", qsTr("Shapes")],
            ["M", qsTr("Selection")], ["Z", qsTr("Zoom")], ["H", qsTr("Pan")], ["R", qsTr("Rotate")],
            //: A key held while dragging; %1 is the key's name (Space).
            [qsTr("%1 + drag").arg(key("Space")), qsTr("Pan")],
            //: Two keys held while dragging; %1 and %2 are their names (Space, Ctrl).
            [qsTr("%1 + %2 + drag").arg(key("Space")).arg(key("Ctrl")), qsTr("Zoom")],
            [qsTr("%1 + %2 + drag").arg(key("Space")).arg(key("Shift")), qsTr("Rotate")],
            ["+ / −", qsTr("Zoom in / out")]] },
        { title: qsTr("Brush"), keys: [
            //: Either of two keys; %1 and %2 are the keys.
            [qsTr("%1 or %2").arg("[").arg("X"), qsTr("Smaller")], [qsTr("%1 or %2").arg("]").arg("C"), qsTr("Larger")],
            ["1 – 9", qsTr("Opacity 10 – 90%")], ["0", qsTr("Opacity 100%")]] },
        { title: qsTr("Pins"), keys: [
            ["P", qsTr("New pin")], ["L", qsTr("Next pin")], ["J", qsTr("Previous pin")], ["Ctrl+L", qsTr("Last pin")],
            ["Ctrl+J", qsTr("First pin")], ["A", qsTr("View all pins")]] },
        { title: qsTr("Canvas"), keys: [
            ["Ctrl+Z", qsTr("Undo")], ["Ctrl+Shift+Z", qsTr("Redo")], ["Ctrl+R", qsTr("Reset canvas view")],
            ["Ctrl+Shift+R", qsTr("View all strokes")], ["Ctrl+F", qsTr("Flip horizontally")], ["Ctrl+U", qsTr("Flip vertically")],
            ["Tab", qsTr("Hide interface")], ["Ctrl+W", qsTr("Window opacity")], ["> / <", qsTr("More / less opaque")]] },
        { title: qsTr("Selection"), keys: [
            ["Ctrl+D", qsTr("Deselect")], ["Ctrl+X", qsTr("Cut")], ["Ctrl+C", qsTr("Copy")], ["Ctrl+V", qsTr("Paste")],
            ["Ctrl+T", qsTr("Transform selection")]] },
        { title: qsTr("Layers"), keys: [
            ["Ctrl+Shift+N", qsTr("New layer")], ["Ctrl+Shift+F", qsTr("Flip horizontally")], ["Ctrl+Shift+U", qsTr("Flip vertically")],
            ["Ctrl+]", qsTr("Move up")], ["Ctrl+[", qsTr("Move down")], ["Ctrl+Shift+E", qsTr("Merge down")]] },
        { title: qsTr("File"), keys: [
            ["Ctrl+N", qsTr("New")], ["Ctrl+O", qsTr("Open")], ["Ctrl+S", qsTr("Save")], ["Ctrl+Shift+S", qsTr("Save as")],
            ["Ctrl+I", qsTr("Import image")], ["Ctrl+E", qsTr("Export image")], ["Ctrl+K", qsTr("Preferences")]]
            .concat(menuButton ? [["F10", qsTr("Menu")]] : []) },
        { title: qsTr("Playback"), keys: [
            [playbackKey, qsTr("Play back drawing")], [key("Space"), qsTr("Play / pause")], [key("Esc"), qsTr("Stop playback")]] }
    ]

    // Mischief's column widths, wider for longer text (translations): the
    // keys right-aligned in one width, so every group lines up.
    FontMetrics { id: keyFont; font.pixelSize: 12; font.bold: true }
    FontMetrics { id: actionFont; font.pixelSize: 12 }
    // The widest of column `i` (0 keys, 1 what they do) in `metrics`.
    function widest(i, metrics) {
        let w = 0
        for (const g of groups)
            for (const k of g.keys)
                w = Math.max(w, metrics.advanceWidth(i === 0 ? keyText(k[0]) : k[1]))
        return Math.ceil(w)
    }
    readonly property real keyWidth: Math.max(120, widest(0, keyFont))
    readonly property real columnWidth: Math.max(260, keyWidth + 8 + widest(1, actionFont))

    background: Rectangle {
        color: T.panel
        radius: 7
        border.color: T.panelBorder
        HoverHandler { cursorShape: Qt.ArrowCursor }
    }

    contentItem: Column {
        spacing: 14
        Text { text: qsTr("Shortcut Keys"); font.pixelSize: 17; font.bold: true; color: T.text }
        Flow {
            width: 3 * sheet.columnWidth + 2 * 24
            spacing: 24
            Repeater {
                model: sheet.groups
                Column {
                    required property var modelData
                    width: sheet.columnWidth
                    spacing: 3
                    Text { text: modelData.title; font.pixelSize: 13; font.bold: true; color: T.accent; bottomPadding: 2 }
                    Repeater {
                        model: modelData.keys
                        Row {
                            required property var modelData
                            spacing: 8
                            Text {
                                width: sheet.keyWidth
                                horizontalAlignment: Text.AlignRight
                                text: sheet.keyText(modelData[0])
                                font.pixelSize: 12
                                font.bold: true
                                color: T.text
                            }
                            Text { text: modelData[1]; font.pixelSize: 12; color: T.text }
                        }
                    }
                }
            }
        }
    }
}
