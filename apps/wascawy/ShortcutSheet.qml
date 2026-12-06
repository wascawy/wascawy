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

    // "Ctrl+Shift+R" as shown on this platform (⇧⌘R on macOS).
    function keyText(k) {
        if (!macOS)
            return k
        return k.replace(/ \+ Ctrl \+ /g, " + ⌘ + ").replace(/ \+ Shift \+ /g, " + ⇧ + ").replace(/Ctrl\+Shift\+/g, "⇧⌘").replace(/Shift\+/g, "⇧").replace(/Ctrl\+/g, "⌘")
    }

    readonly property var groups: [
        { title: "Tools", keys: [
            ["B", "Brush"], ["E", "Eraser"], ["I", "Colour picker"], ["U", "Shapes"], ["M", "Selection"],
            ["Z", "Zoom"], ["H", "Pan"], ["R", "Rotate"], ["Space + drag", "Pan"], ["Space + Ctrl + drag", "Zoom"],
            ["Space + Shift + drag", "Rotate"], ["+ / −", "Zoom in / out"]] },
        { title: "Brush", keys: [
            ["[ or X", "Smaller"], ["] or C", "Larger"], ["1 – 9", "Opacity 10 – 90%"], ["0", "Opacity 100%"]] },
        { title: "Pins", keys: [
            ["P", "New pin"], ["L", "Next pin"], ["J", "Previous pin"], ["Ctrl+L", "Last pin"],
            ["Ctrl+J", "First pin"], ["A", "View all pins"]] },
        { title: "Canvas", keys: [
            ["Ctrl+Z", "Undo"], ["Ctrl+Shift+Z", "Redo"], ["Ctrl+R", "Reset canvas view"],
            ["Ctrl+Shift+R", "View all strokes"], ["Ctrl+F", "Flip horizontally"], ["Ctrl+U", "Flip vertically"],
            ["Tab", "Hide interface"], ["Ctrl+W", "Window opacity"], ["> / <", "More / less opaque"]] },
        { title: "Selection", keys: [
            ["Ctrl+D", "Deselect"], ["Ctrl+X", "Cut"], ["Ctrl+C", "Copy"], ["Ctrl+V", "Paste"],
            ["Ctrl+T", "Transform selection"]] },
        { title: "Layers", keys: [
            ["Ctrl+Shift+N", "New layer"], ["Ctrl+Shift+F", "Flip horizontally"], ["Ctrl+Shift+U", "Flip vertically"],
            ["Ctrl+]", "Move up"], ["Ctrl+[", "Move down"], ["Ctrl+Shift+E", "Merge down"]] },
        { title: "File", keys: [
            ["Ctrl+N", "New"], ["Ctrl+O", "Open"], ["Ctrl+S", "Save"], ["Ctrl+Shift+S", "Save as"], ["Ctrl+I", "Import image"],
            ["Ctrl+E", "Export image"], ["Ctrl+K", "Preferences"]].concat(menuButton ? [["F10", "Menu"]] : []) }
    ]

    background: Rectangle {
        color: T.panel
        radius: 7
        border.color: T.panelBorder
        HoverHandler { cursorShape: Qt.ArrowCursor }
    }

    contentItem: Column {
        spacing: 14
        Text { text: "Shortcut Keys"; font.pixelSize: 17; font.bold: true; color: T.text }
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
