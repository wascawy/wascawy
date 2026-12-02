import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import QtQuick.Layouts
import Kurrawong

ApplicationWindow {
    id: win
    width: 1280
    height: 860
    visible: true
    title: "Kurrawong" + (canvas.modified ? " •" : "")

    palette.window: "#f4f4f4"
    palette.windowText: "black"
    palette.text: "black"
    palette.button: "#e8e8e8"
    palette.buttonText: "black"
    palette.highlight: "#3874d8"

    function save() {
        if (canvas.savePath.toString() === "")
            saveDialog.open()
        else
            canvas.saveAs(canvas.savePath)
    }

    Shortcut { sequence: StandardKey.New; onActivated: canvas.newDocument() }
    Shortcut { sequence: StandardKey.Open; onActivated: openDialog.open() }
    Shortcut { sequence: StandardKey.Save; onActivated: win.save() }
    Shortcut { sequence: StandardKey.SaveAs; onActivated: saveDialog.open() }
    Shortcut { sequence: StandardKey.Undo; onActivated: canvas.undo() }
    Shortcut { sequence: "E"; onActivated: canvas.eraser = !canvas.eraser }

    header: ToolBar {
        ColumnLayout {
            anchors.fill: parent
            spacing: 2
            RowLayout {
                Layout.leftMargin: 8
                spacing: 6
                Button { text: "New"; onClicked: canvas.newDocument() }
                Button { text: "Open…"; onClicked: openDialog.open() }
                Button { text: "Save"; onClicked: win.save() }
                Button { text: "Save As…"; onClicked: saveDialog.open() }
                Button { text: "Undo"; enabled: canvas.canUndo; onClicked: canvas.undo() }
                Button { text: "Reset view"; onClicked: canvas.resetView() }
                Label {
                    text: canvas.status
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }
            }
            RowLayout {
                Layout.leftMargin: 8
                Layout.bottomMargin: 4
                spacing: 6
                ButtonGroup { id: brushes }
                Repeater {
                    model: ["Marker", "Pencil", "Chisel"]
                    delegate: Button {
                        required property int index
                        required property string modelData
                        text: modelData
                        checkable: true
                        checked: canvas.brush === index && !canvas.eraser
                        ButtonGroup.group: brushes
                        onClicked: { canvas.eraser = false; canvas.brush = index }
                    }
                }
                Button {
                    text: "Eraser"
                    checkable: true
                    checked: canvas.eraser
                    onClicked: canvas.eraser = !canvas.eraser
                }
                Label { text: "Size" }
                Slider {
                    from: 1; to: 128; value: canvas.brushSize
                    onMoved: canvas.brushSize = value
                    Layout.preferredWidth: 140
                }
                Label { text: Math.round(canvas.brushSize); Layout.preferredWidth: 28 }
                Label { text: "Opacity" }
                Slider {
                    from: 0.05; to: 1; value: canvas.brushOpacity
                    onMoved: canvas.brushOpacity = value
                    Layout.preferredWidth: 110
                }
                Repeater {
                    model: ["#000000", "#ffffff", "#e53935", "#fb8c00", "#fdd835", "#43a047", "#1e88e5", "#8e24aa", "#6d4c41", "#9e9e9e"]
                    delegate: Rectangle {
                        required property string modelData
                        width: 22; height: 22; radius: 11
                        color: modelData
                        border.width: Qt.colorEqual(canvas.color, modelData) ? 3 : 1
                        border.color: Qt.colorEqual(canvas.color, modelData) ? "#3874d8" : "#888"
                        MouseArea { anchors.fill: parent; onClicked: canvas.color = parent.modelData }
                    }
                }
                Item { Layout.fillWidth: true }
            }
        }
    }

    DocCanvas {
        id: canvas
        anchors.fill: parent
        focus: true
        Component.onCompleted: if (initialFile.toString() !== "") open(initialFile)
    }

    FileDialog {
        id: openDialog
        nameFilters: ["Mischief drawings (*.art)"]
        onAccepted: canvas.open(selectedFile)
    }
    FileDialog {
        id: saveDialog
        fileMode: FileDialog.SaveFile
        defaultSuffix: "art"
        nameFilters: ["Mischief drawings (*.art)"]
        onAccepted: canvas.saveAs(selectedFile)
    }
}
