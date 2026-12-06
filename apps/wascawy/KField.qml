// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

// Small number/text field. `committed` fires when editing finishes.
TextField {
    id: f
    signal committed(string value)
    // Text follows the enclosing panel's size.
    readonly property real panelFont: {
        for (let p = parent; p; p = p.parent)
            if (p.fontSize !== undefined) return p.fontSize
        return 15
    }
    implicitWidth: 66
    implicitHeight: panelFont * 1.5
    font.pixelSize: panelFont * 0.95
    color: T.text
    leftPadding: 6
    rightPadding: 6
    topPadding: 2
    bottomPadding: 2
    selectByMouse: true
    background: Rectangle { color: T.field; border.color: "#8d8b86"; border.width: 1 }
    onEditingFinished: f.committed(f.text)
}
