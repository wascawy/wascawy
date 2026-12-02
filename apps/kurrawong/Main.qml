import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import QtQuick.Layouts
import Kurrawong

ApplicationWindow {
    width: 1280
    height: 860
    visible: true
    title: "Kurrawong"

    palette.window: "#f4f4f4"
    palette.windowText: "black"
    palette.text: "black"
    palette.button: "#e8e8e8"
    palette.buttonText: "black"

    header: ToolBar {
        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 8
            spacing: 8
            Button { text: "Open…"; onClicked: openDialog.open() }
            Button { text: "Reset view"; onClicked: canvas.resetView() }
            Label {
                text: canvas.status
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
        }
    }

    DocCanvas {
        id: canvas
        anchors.fill: parent
        source: initialFile
    }

    FileDialog {
        id: openDialog
        nameFilters: ["Mischief drawings (*.art)"]
        onAccepted: canvas.source = selectedFile
    }
}
