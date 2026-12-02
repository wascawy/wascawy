import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

// Small number/text field. `committed` fires when editing finishes.
TextField {
    id: f
    signal committed(string value)
    implicitWidth: 66
    implicitHeight: 28
    font.pixelSize: 15
    color: T.text
    leftPadding: 6
    rightPadding: 6
    topPadding: 2
    bottomPadding: 2
    selectByMouse: true
    background: Rectangle { color: T.field; border.color: "#8d8b86"; border.width: 1 }
    onEditingFinished: f.committed(f.text)
}
