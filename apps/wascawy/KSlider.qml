import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

Slider {
    id: s
    implicitHeight: 24
    padding: 0
    background: Rectangle {
        x: s.leftPadding
        y: s.topPadding + (s.availableHeight - height) / 2
        width: s.availableWidth
        height: 12
        color: T.track
        Rectangle { width: s.visualPosition * parent.width; height: parent.height; color: T.accent }
    }
    handle: Rectangle {
        x: s.leftPadding + s.visualPosition * (s.availableWidth - width)
        y: s.topPadding + (s.availableHeight - height) / 2
        width: 7
        height: 20
        radius: 2
        color: "white"
        border.color: "#8d8b86"
    }
}
