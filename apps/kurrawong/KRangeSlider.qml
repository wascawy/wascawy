import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T

RangeSlider {
    id: s
    implicitHeight: 24
    padding: 0
    background: Rectangle {
        x: s.leftPadding
        y: s.topPadding + (s.availableHeight - height) / 2
        width: s.availableWidth
        height: 12
        color: T.track
        Rectangle {
            x: s.first.visualPosition * parent.width
            width: (s.second.visualPosition - s.first.visualPosition) * parent.width
            height: parent.height
            color: T.accent
        }
    }
    first.handle: Rectangle {
        x: s.leftPadding + s.first.visualPosition * (s.availableWidth - width)
        y: s.topPadding + (s.availableHeight - height) / 2
        width: 7; height: 20; radius: 2; color: "white"; border.color: "#8d8b86"
    }
    second.handle: Rectangle {
        x: s.leftPadding + s.second.visualPosition * (s.availableWidth - width)
        y: s.topPadding + (s.availableHeight - height) / 2
        width: 7; height: 20; radius: 2; color: "white"; border.color: "#8d8b86"
    }
}
