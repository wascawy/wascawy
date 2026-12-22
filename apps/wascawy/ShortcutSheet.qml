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
        return qsTranslate(qtKeys, name)
    }
    // A key combination such as "Ctrl+Shift+R" as shown here: ⇧⌘R on
    // macOS, Strg+Umschalt+R in German. Other text is shown as it is.
    function keyText(k) {
        const parts = k.split("+")
        const last = parts.pop()
        if (parts.length === 0 || last === "" || !parts.every(m => m === "Ctrl" || m === "Shift"))
            return k === "Tab" ? key(k) : k
        // macOS puts Shift before Command.
        const mods = macOS ? parts.slice().sort().reverse() : parts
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
            .concat(menuButton ? [["F10", qsTr("Menu")]] : []) }
    ]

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
            width: 3 * 260 + 2 * 24
            spacing: 24
            Repeater {
                model: sheet.groups
                Column {
                    required property var modelData
                    width: 260
                    spacing: 3
                    Text { text: modelData.title; font.pixelSize: 13; font.bold: true; color: T.accent; bottomPadding: 2 }
                    Repeater {
                        model: modelData.keys
                        Row {
                            required property var modelData
                            spacing: 8
                            Text {
                                width: 120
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
