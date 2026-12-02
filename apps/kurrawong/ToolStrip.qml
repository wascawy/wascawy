import QtQuick
import "theme.js" as T
import "icons.js" as Icons

// The tool strip: view tools, brush and eraser, (shape and selection tools
// to come), undo and redo.
KPanel {
    id: strip
    required property var app
    required property var canvas
    cornerSide: "none"

    component Sep: Item {
        width: 50
        height: 9
        Rectangle { anchors.centerIn: parent; width: parent.width; height: 1; color: T.divider }
    }
    component Tool: KButton {
        anchors.horizontalCenter: parent.horizontalCenter
        width: 46
        height: 42
        iconSize: 32
        iconLine: 1.5
    }

    Column {
        width: 50
        topPadding: 4
        bottomPadding: 6
        spacing: 0
        Tool { icon: Icons.zoom; tip: "Zoom: drag up or down"; checked: canvas.mode === 1; onClicked: canvas.mode = 1 }
        Tool { icon: Icons.pan; tip: "Pan (or hold Space)"; checked: canvas.mode === 2; onClicked: canvas.mode = 2 }
        Tool { icon: Icons.rotate; tip: "Rotate the view"; checked: canvas.mode === 3; onClicked: canvas.mode = 3 }
        Sep {}
        Tool {
            icon: Icons.brush; tip: "Brush (B)"
            checked: canvas.mode === 0 && !app.erasing
            onClicked: { canvas.mode = 0; app.erasing = false }
        }
        Tool {
            icon: Icons.eraser; tip: "Eraser (E)"
            checked: canvas.mode === 0 && app.erasing
            onClicked: { canvas.mode = 0; app.erasing = true }
        }
        Tool { icon: Icons.eyedropper; tip: "Colour picker (I)"; checked: canvas.mode === 7; onClicked: canvas.mode = 7 }
        Sep {}
        Tool { icon: Icons.shapes; tip: "Shapes (not yet)"; enabled: false }
        Tool { icon: Icons.select; tip: "Selection (not yet)"; enabled: false }
        Sep {}
        Tool { icon: Icons.undo; tip: "Undo"; enabled: canvas.canUndo; onClicked: canvas.undo() }
        Tool { icon: Icons.redo; tip: "Redo"; enabled: canvas.canRedo; onClicked: canvas.redo() }
    }
}
