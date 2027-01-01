// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import "theme.js" as T
import "icons.js" as Icons

// Playback's screen: the drawing alone, with a bar of controls along the
// bottom (play or pause, the scrubber, the time, the camera, the length,
// leave). While
// it plays, the bar and the pointer fade away when the pointer rests; a
// move brings them back. A click or tap on the drawing plays or pauses,
// as Space does. Presses never reach the canvas: playback's view is its
// camera's.
Item {
    id: root
    required property var canvas
    property real uiScale: 1
    // The lengths offered, in seconds (DocCanvas allows 5 to 600).
    readonly property var lengths: [10, 20, 30, 60, 120, 300, 600]
    signal lengthChosen(real seconds)
    signal followChosen(bool follow)
    // The length menu is open (Esc closes it before it stops playback).
    readonly property bool menuOpen: lengthPopup.opened

    visible: canvas.playback
    // The canvas leaves pen presses here (see DocCanvas::handleWindowTablet).
    property bool blocksPen: true

    property bool awake: true
    readonly property bool shown: !canvas.playing || awake || barHover.hovered || scrubber.pressed || lengthPopup.opened
    function wake() {
        awake = true
        idle.restart()
    }
    onVisibleChanged: if (visible) wake()
    Timer { id: idle; interval: 2500; onTriggered: root.awake = false }

    // "1:05", minutes and seconds.
    function clock(seconds) {
        const s = Math.max(0, Math.floor(seconds + 1e-6))
        return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0")
    }
    function lengthText(seconds) {
        //: A playback length in minutes; keep %1.
        return seconds >= 60 ? qsTr("%1 min").arg(seconds / 60)
            //: A playback length in seconds; keep %1.
            : qsTr("%1 s").arg(seconds)
    }

    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: root.shown ? Qt.ArrowCursor : Qt.BlankCursor
        onPositionChanged: root.wake()
        onClicked: {
            root.canvas.playing = !root.canvas.playing
            root.wake()
        }
        onWheel: wheel => wheel.accepted = true
    }

    Rectangle {
        id: bar
        property bool blocksPen: true
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 20
        scale: root.uiScale
        transformOrigin: Item.Bottom
        width: Math.max(320, Math.min(720, root.width / root.uiScale - 40))
        height: 48
        radius: 8
        color: T.panel
        border.color: T.panelBorder
        opacity: root.shown ? 1 : 0
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: 250 } }
        HoverHandler { id: barHover; cursorShape: Qt.ArrowCursor }
        // Presses between the controls stay here (they'd play or pause).
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; onPressed: root.wake() }

        KButton {
            id: playButton
            anchors.left: parent.left
            anchors.leftMargin: 4
            anchors.verticalCenter: parent.verticalCenter
            icon: root.canvas.playing ? Icons.pause : Icons.play
            tip: root.canvas.playing ? qsTr("Pause (Space)") : qsTr("Play (Space)")
            onClicked: {
                root.canvas.playing = !root.canvas.playing
                root.wake()
            }
        }
        KSlider {
            id: scrubber
            anchors.left: playButton.right
            anchors.leftMargin: 6
            anchors.right: timeText.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            focusPolicy: Qt.NoFocus
            from: 0
            to: root.canvas.playbackDuration
            value: root.canvas.playbackTime
            // Dragging pauses; playing goes on from where it's let go.
            property bool resume: false
            onPressedChanged: {
                if (pressed) {
                    resume = root.canvas.playing
                    root.canvas.playing = false
                } else if (resume) {
                    root.canvas.playing = true
                }
                root.wake()
            }
            onMoved: root.canvas.playbackTime = value
        }
        Text {
            id: timeText
            anchors.right: followButton.left
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            text: root.clock(root.canvas.playbackTime) + " / " + root.clock(root.canvas.playbackDuration)
            color: T.text
            font.pixelSize: 14
            font.features: { "tnum": 1 } // the width stays put as it counts
        }
        KButton {
            id: followButton
            anchors.right: lengthButton.left
            anchors.rightMargin: 4
            anchors.verticalCenter: parent.verticalCenter
            icon: Icons.follow
            checked: root.canvas.playbackFollow
            tip: root.canvas.playbackFollow ? qsTr("Following the artist (click for the whole drawing)")
                                            : qsTr("Showing the whole drawing (click to follow the artist)")
            onClicked: {
                root.followChosen(!root.canvas.playbackFollow)
                root.wake()
            }
        }
        KTextButton {
            id: lengthButton
            anchors.right: closeButton.left
            anchors.rightMargin: 4
            anchors.verticalCenter: parent.verticalCenter
            width: 64
            text: root.lengthText(root.canvas.playbackDuration)
            onClicked: lengthPopup.open()
            ToolTip.visible: lengthHover.hovered && !lengthPopup.opened
            ToolTip.text: qsTr("Playback length")
            ToolTip.delay: 700
            HoverHandler { id: lengthHover; acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad }
            Popup {
                id: lengthPopup
                y: -height - 8
                x: (parent.width - width) / 2
                padding: 4
                background: Rectangle { radius: 6; color: T.panel; border.color: T.panelBorder }
                contentItem: Column {
                    spacing: 2
                    Repeater {
                        model: root.lengths
                        Rectangle {
                            required property real modelData
                            width: 72
                            height: 28
                            radius: 4
                            readonly property bool current: modelData === root.canvas.playbackDuration
                            color: lengthArea.pressed ? T.tab : current ? T.selectedFill : "transparent"
                            Text {
                                anchors.centerIn: parent
                                text: root.lengthText(parent.modelData)
                                color: T.text
                                font.pixelSize: 13
                            }
                            MouseArea {
                                id: lengthArea
                                anchors.fill: parent
                                onClicked: {
                                    root.lengthChosen(parent.modelData)
                                    lengthPopup.close()
                                }
                            }
                        }
                    }
                }
            }
        }
        KButton {
            id: closeButton
            anchors.right: parent.right
            anchors.rightMargin: 4
            anchors.verticalCenter: parent.verticalCenter
            icon: Icons.close
            iconSize: 22
            tip: qsTr("Stop playback (Esc)")
            onClicked: root.canvas.stopPlayback()
        }
    }
}
