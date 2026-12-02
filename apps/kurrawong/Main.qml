import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import QtQuick.Window
import QtCore
import Qt.labs.platform as Platform
import Kurrawong
import "theme.js" as T
import "presets.js" as Presets

// Kurrawong's window: the canvas fills it and the panels float on top,
// laid out like Mischief's (colour top left, brushes bottom left, tools on
// the right, layers and pins bottom right).
ApplicationWindow {
    id: app
    width: 1400
    height: 900
    visible: true
    color: "white"
    title: canvas.documentName + (canvas.modified ? " — Edited" : "")

    // ---- Pen state: six brush and six eraser slots, one shared colour ----
    property var brushSlots: Presets.brushes.slice()
    property var eraserSlots: Presets.erasers.slice()
    property int brushIndex: 0
    property int eraserIndex: 0
    property bool erasing: false
    property color penColor: "black"
    property var swatches: Array(16).fill("")
    property bool panelsVisible: true
    // Panel size: 1 matches Mischief; 1.5 and 2 are larger.
    property real uiScale: settings.panelSize
    readonly property var slots: erasing ? eraserSlots : brushSlots
    readonly property int slotIndex: erasing ? eraserIndex : brushIndex
    readonly property var slot: slots[slotIndex]

    function selectSlot(i) {
        if (erasing) eraserIndex = i
        else brushIndex = i
    }
    function updateSlot(changes) {
        const list = slots.slice()
        list[slotIndex] = Object.assign({}, list[slotIndex], changes)
        if (erasing) eraserSlots = list
        else brushSlots = list
        settings.brushes = JSON.stringify(brushSlots)
        settings.erasers = JSON.stringify(eraserSlots)
    }
    // Size slider positions are quadratic in pixels (0..200 px).
    function sizeToPos(px) { return Math.sqrt(Math.max(0, px) / 200) }
    function posToSize(v) { return 200 * v * v }
    // The smallest size (full pressure range ends there) is stored as
    // Mischief's pressure sensitivity: min = size × (1 − sizeMin).
    function setMinSize(px) {
        const size = slot.size
        updateSlot({ sizeMin: Math.max(0, Math.min(1, 1 - (Number(px) || 0) / size)) })
    }
    function setMaxSize(px) {
        const minPx = slot.size * (1 - slot.sizeMin)
        const size = Math.max(0.5, px)
        updateSlot({ size: size, sizeMin: Math.max(0, Math.min(1, 1 - Math.min(minPx, size) / size)) })
    }
    function previewUrl(s, eraser, bg) {
        const c = Qt.lighter(bg, 1.0)
        const rgb = v => Math.round(v * 255)
        const ink = eraser ? "255,255,255" : "0,0,0"
        // Previews are drawn at the screen's pixel ratio (2× on Retina); the
        // brush is scaled to match.
        return "image://brush/" + [s.kind, ink, (s.size * Screen.devicePixelRatio).toFixed(2), s.sizeMin.toFixed(3), s.opacity.toFixed(3),
                                   s.opacityMin.toFixed(3), (s.noise || 0).toFixed(2), rgb(c.r), rgb(c.g), rgb(c.b)].join(",")
    }
    function setSwatch(i, c) {
        const list = swatches.slice()
        list[i] = c
        swatches = list
        settings.swatches = JSON.stringify(list)
    }
    function clearSwatches() {
        swatches = Array(16).fill("")
        settings.swatches = ""
    }
    function save() {
        if (canvas.savePath.toString() === "")
            saveDialog.open()
        else
            canvas.saveAs(canvas.savePath)
    }

    Settings {
        id: settings
        category: "pens"
        property string brushes: ""
        property string erasers: ""
        property string swatches: ""
        property string color: "#000000"
        property real panelSize: 1
    }
    Component.onCompleted: {
        try {
            if (settings.brushes) brushSlots = JSON.parse(settings.brushes)
            if (settings.erasers) eraserSlots = JSON.parse(settings.erasers)
            if (settings.swatches) swatches = JSON.parse(settings.swatches)
        } catch (e) {
            console.warn("ignoring saved pen settings:", e)
        }
        penColor = settings.color
    }
    onPenColorChanged: settings.color = penColor.toString()

    // ---- Canvas and panels ----
    DocCanvas {
        id: canvas
        anchors.fill: parent
        focus: true
        tool: ({
            kind: app.slot.kind,
            color: app.penColor,
            size: app.slot.size,
            sizeMin: app.slot.sizeMin,
            opacity: app.slot.opacity,
            opacityMin: app.slot.opacityMin,
            noise: app.slot.noise || 0,
            eraser: app.erasing
        })
        onPressed: app.flyoutAnchor = null
        Component.onCompleted: if (initialFile.toString() !== "") open(initialFile)
    }

    ColorPanel { app: app; fit: 0.5; visible: app.panelsVisible }
    BrushPanel { id: brushPanel; app: app; fit: 0.5; dockBottom: true; visible: app.panelsVisible }
    ToolStrip { app: app; canvas: canvas; fit: 0.7; dockRight: true; visible: app.panelsVisible }
    LayersPanel { canvas: canvas; fit: 0.667; dockRight: true; dockBottom: true; expanded: true; visible: app.panelsVisible }

    // Size / opacity slider that pops out beside the compact brush panel.
    property Item flyoutAnchor: null
    property string flyoutKind: ""
    function toggleFlyout(anchor, kind) {
        if (flyoutAnchor === anchor) {
            flyoutAnchor = null
            return
        }
        flyoutKind = kind
        flyoutAnchor = anchor
    }
    Rectangle {
        id: flyout
        visible: app.flyoutAnchor !== null && app.panelsVisible && !brushPanel.expanded
        readonly property point at: app.flyoutAnchor
            ? app.flyoutAnchor.mapToItem(app.contentItem, app.flyoutAnchor.width, 0) : Qt.point(0, 0)
        scale: brushPanel.scale
        transformOrigin: Item.TopLeft
        x: brushPanel.x + brushPanel.shownWidth + 6
        y: at.y + (app.flyoutAnchor ? app.flyoutAnchor.height * scale / 2 : 0) - height * scale / 2
        width: 270
        height: 42
        radius: 6
        color: T.panel
        border.color: T.panelBorder
        KSlider {
            anchors.fill: parent
            anchors.leftMargin: 12
            anchors.rightMargin: 12
            from: app.flyoutKind === "size" ? 0.05 : 0.01
            to: 1
            value: app.flyoutKind === "size" ? app.sizeToPos(app.slot.size) : app.slot.opacity
            onMoved: {
                if (app.flyoutKind === "size") app.setMaxSize(app.posToSize(value))
                else app.updateSlot({ opacity: value })
            }
        }
    }

    // Transient messages (couldn't open, couldn't save, file notes).
    Rectangle {
        visible: canvas.status !== ""
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 16
        width: statusText.implicitWidth + 28
        height: 34
        radius: 17
        color: "#cc333333"
        Text { id: statusText; anchors.centerIn: parent; text: canvas.status; color: "white"; font.pixelSize: 14 }
    }

    // ---- Keys and menus ----
    Shortcut { sequence: "B"; onActivated: { canvas.mode = 0; app.erasing = false } }
    Shortcut { sequence: "E"; onActivated: { canvas.mode = 0; app.erasing = true } }
    Shortcut { sequence: "Tab"; onActivated: app.panelsVisible = !app.panelsVisible }

    Platform.MenuBar {
        Platform.Menu {
            title: "File"
            Platform.MenuItem { text: "New"; shortcut: StandardKey.New; onTriggered: canvas.newDocument() }
            Platform.MenuItem { text: "Open…"; shortcut: StandardKey.Open; onTriggered: openDialog.open() }
            Platform.MenuSeparator {}
            Platform.MenuItem { text: "Save"; shortcut: StandardKey.Save; onTriggered: app.save() }
            Platform.MenuItem { text: "Save As…"; shortcut: StandardKey.SaveAs; onTriggered: saveDialog.open() }
        }
        Platform.Menu {
            title: "Edit"
            Platform.MenuItem { text: "Undo"; shortcut: StandardKey.Undo; enabled: canvas.canUndo; onTriggered: canvas.undo() }
            Platform.MenuItem { text: "Redo"; shortcut: StandardKey.Redo; enabled: canvas.canRedo; onTriggered: canvas.redo() }
        }
        Platform.Menu {
            title: "View"
            Platform.MenuItem { text: "Reset View"; shortcut: "Ctrl+0"; onTriggered: canvas.resetView() }
            Platform.MenuItem {
                text: app.panelsVisible ? "Hide Panels" : "Show Panels"
                onTriggered: app.panelsVisible = !app.panelsVisible
            }
            Platform.Menu {
                title: "Panel Size"
                Platform.MenuItem { text: "Small (like Mischief)"; checkable: true; checked: app.uiScale === 1; onTriggered: settings.panelSize = 1 }
                Platform.MenuItem { text: "Medium"; checkable: true; checked: app.uiScale === 1.5; onTriggered: settings.panelSize = 1.5 }
                Platform.MenuItem { text: "Large"; checkable: true; checked: app.uiScale === 2; onTriggered: settings.panelSize = 2 }
            }
        }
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
