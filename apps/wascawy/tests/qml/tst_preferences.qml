// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtTest
import "../qml"

// Preferences from the keyboard: Tab stops (which depend on the
// platform's tab focus setting, see tst_qml.cpp), choosing in rows,
// switching pages, and Return for OK.
Item {
    id: root
    width: 1000
    height: 800
    property var lastAccepted: null

    PreferencesDialog {
        id: dialog
        languages: [{code: "en_AU", name: "English (Australia)"}]
        onAccepted: (c, s, z, l) => root.lastAccepted = [c, s, z, l]
    }

    TestCase {
        name: "Preferences"
        when: windowShown

        readonly property bool allControls: Application.styleHints.tabFocusBehavior === Qt.TabFocusAllControls

        function init() {
            root.lastAccepted = null
            dialog.page = 0
            dialog.show(3, 0, false, "")
            tryVerify(() => dialog.opened)
        }
        function cleanup() {
            dialog.close()
            tryVerify(() => !dialog.visible)
        }
        function focused() { return root.Window.activeFocusItem }

        // The sidebar has focus on opening; Tab visits each stop once and
        // wraps; Shift+Tab goes back. Drawing has three rows of choices,
        // and with all controls also Reset, Cancel and OK.
        function test_tabVisitsEachStop() {
            const sidebar = focused()
            verify(sidebar && sidebar.listLike, "the sidebar has focus")
            const seen = [sidebar]
            for (let i = 0; i < 10; ++i) {
                keyClick(Qt.Key_Tab)
                if (focused() === sidebar)
                    break
                verify(seen.indexOf(focused()) < 0, "each stop once")
                seen.push(focused())
            }
            compare(focused(), sidebar, "Tab wraps")
            compare(seen.length, allControls ? 7 : 4)
            keyClick(Qt.Key_Backtab, Qt.ShiftModifier)
            compare(focused(), seen[seen.length - 1])
        }

        function test_arrowsPickInARow() {
            keyClick(Qt.Key_Tab)           // the cursor row
            compare(dialog.cursorStyle, 3) // System, the last
            keyClick(Qt.Key_Left)
            compare(dialog.cursorStyle, 2)
            keyClick(Qt.Key_Home)
            compare(dialog.cursorStyle, 0)
            keyClick(Qt.Key_Left)          // stays at the first
            compare(dialog.cursorStyle, 0)
            keyClick(Qt.Key_Right)
            compare(dialog.cursorStyle, 1)
            keyClick(Qt.Key_End)
            compare(dialog.cursorStyle, 3)
            keyClick(Qt.Key_Tab)           // smoothing
            keyClick(Qt.Key_Right)
            compare(dialog.smoothing, 1)
            keyClick(Qt.Key_Tab)           // scale with zoom: On, Off
            keyClick(Qt.Key_Left)
            compare(dialog.scaleBrush, true)
        }

        function test_pageKeys() {
            keyClick(Qt.Key_Tab, Qt.MetaModifier)    // macOS Control+Tab
            compare(dialog.page, 1)
            keyClick(Qt.Key_Tab, Qt.ControlModifier) // Ctrl+Tab elsewhere
            compare(dialog.page, 2)
            keyClick(Qt.Key_Tab, Qt.ControlModifier) // wraps
            compare(dialog.page, 0)
            keyClick(Qt.Key_Backtab, Qt.MetaModifier | Qt.ShiftModifier)
            compare(dialog.page, 2)
            keyClick(Qt.Key_BraceLeft, Qt.ControlModifier | Qt.ShiftModifier) // Cmd+{
            compare(dialog.page, 1)
            keyClick(Qt.Key_PageDown, Qt.ControlModifier)
            compare(dialog.page, 2)
            // From inside a page too, not only the sidebar.
            keyClick(Qt.Key_Tab)
            verify(focused().listLike)
            keyClick(Qt.Key_Tab, Qt.MetaModifier)
            compare(dialog.page, 0)
        }

        function test_sidebarArrows() {
            keyClick(Qt.Key_Down)
            compare(dialog.page, 1)
            keyClick(Qt.Key_End)
            compare(dialog.page, 2)
            keyClick(Qt.Key_Down)          // stays at the last
            compare(dialog.page, 2)
            keyClick(Qt.Key_Home)
            compare(dialog.page, 0)
        }

        function test_returnIsOk() {
            keyClick(Qt.Key_Tab)
            keyClick(Qt.Key_Left)
            keyClick(Qt.Key_Return)
            tryVerify(() => !dialog.visible)
            compare(root.lastAccepted, [2, 0, false, ""])
        }

        function test_escapeIsCancel() {
            keyClick(Qt.Key_Tab)
            keyClick(Qt.Key_Left)
            keyClick(Qt.Key_Escape)
            tryVerify(() => !dialog.visible)
            compare(root.lastAccepted, null)
        }

        // Pen: the graph, then the presets (Remove Point and Clear are
        // disabled with nothing selected or drawn, so they're skipped).
        function test_penPageStops() {
            dialog.page = 1
            keyClick(Qt.Key_Tab)
            const graph = focused()
            compare(graph.Accessible.role, Accessible.Graphic)
            keyClick(Qt.Key_Tab)
            verify(focused() !== graph && focused().listLike, "the presets")
        }

        // The graph's keys: select with Space, move with the arrows (the
        // ends only up and down), add with Insert, remove with Delete.
        function test_graphKeys() {
            dialog.page = 1
            keyClick(Qt.Key_Tab)
            const editor = focused().parent
            compare(editor.count, 2)
            keyClick(Qt.Key_Insert)        // halfway along the line
            compare(editor.count, 3)
            compare(editor.selected, 1)
            fuzzyCompare(editor.px(1), 0.5, 1e-6)
            keyClick(Qt.Key_Up, Qt.ShiftModifier)
            fuzzyCompare(editor.py(1), 0.6, 1e-6)
            keyClick(Qt.Key_Left)
            fuzzyCompare(editor.px(1), 0.49, 1e-6)
            keyClick(Qt.Key_Space)         // the end point
            compare(editor.selected, 2)
            keyClick(Qt.Key_Left)          // x is fixed at 1
            compare(editor.px(2), 1)
            keyClick(Qt.Key_Down)          // but y can come down to its neighbour's
            fuzzyCompare(editor.py(2), 0.99, 1e-6)
            keyClick(Qt.Key_Delete)        // ends can't be removed
            compare(editor.count, 3)
            keyClick(Qt.Key_Space, Qt.ShiftModifier)
            compare(editor.selected, 1)
            keyClick(Qt.Key_Delete)
            compare(editor.count, 2)
            compare(editor.selected, -1)
        }
    }
}
