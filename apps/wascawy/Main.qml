// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Shapes
// Fusion for the menu bar only (see SystemMenuBar).
import QtQuick.Controls.Fusion as Fusion
import QtQuick.Dialogs
import QtQuick.Window
import QtCore
import Wascawy
import "theme.js" as T
import "presets.js" as Presets
import "palettes.js" as Palettes

// Wascawy's window: the canvas fills it and the panels float on top,
// laid out like Mischief's (colour top left, brushes bottom left, tools on
// the right, layers and pins bottom right).
ApplicationWindow {
    id: app
    width: 1400
    height: 900
    visible: true
    color: "white"
    //: The window title of a drawing with unsaved changes; %1 is its name.
    title: canvas.modified ? qsTr("%1 — Edited").arg(docName) : docName
    // The drawing's name; a new one is "Untitled" (DocCanvas::documentName).
    readonly property string docName: canvas.documentName || qsTr("Untitled")
    // Window ▸ Activate Window Opacity: a see-through window for tracing
    // what's behind it (Mischief: setAlphaValue:, 0.4 to 1 in steps of
    // 0.05). Not every desktop supports it (Wayland doesn't).
    property bool seeThrough: false
    opacity: seeThrough ? layout.windowOpacity : 1
    function stepWindowOpacity(delta) {
        if (seeThrough)
            layout.windowOpacity = Math.round(Math.max(0.4, Math.min(1, layout.windowOpacity + delta)) * 20) / 20
    }

    // ---- Pen state: six brush and six eraser slots, one shared colour ----
    property var brushSlots: Presets.brushes.slice()
    property var eraserSlots: Presets.erasers.slice()
    property int brushIndex: 0
    property int eraserIndex: 0
    // A preset can be selected instead of a slot, as in Mischief: the slot
    // is left as it was, and changes to the preset last for this session
    // only (the lists are not saved; a relaunch is back on a slot).
    property var brushPresets: Presets.presets.slice()
    property var eraserPresets: Presets.presets.slice()
    property int brushPreset: -1
    property int eraserPreset: -1
    property bool erasing: false
    property color penColor: "black"
    // Colour palettes (see palettes.js); one is active, which the compact
    // panel shows.
    readonly property int maxPalettes: Palettes.max
    property var palettes: Palettes.load("", "")
    property int activePalette: 0
    readonly property var swatches: palettes[Math.min(activePalette, palettes.length - 1)].colors
    property bool panelsVisible: true
    // Window ▸ Color Panel, Brush Panel, Layer Panel, Toolbar.
    readonly property bool showColorPanel: layout.colorPanel
    readonly property bool showBrushPanel: layout.brushPanel
    readonly property bool showLayerPanel: layout.layerPanel
    readonly property bool showToolbar: layout.toolbar
    // Panel size: 1 matches Mischief; 1.5 and 2 are larger.
    property real uiScale: settings.panelSize
    readonly property var slots: erasing ? eraserSlots : brushSlots
    readonly property var presets: erasing ? eraserPresets : brushPresets
    readonly property int presetIndex: erasing ? eraserPreset : brushPreset
    // -1 while a preset is selected.
    readonly property int slotIndex: presetIndex >= 0 ? -1 : erasing ? eraserIndex : brushIndex
    // The brush in use: the selected slot's, or the selected preset's.
    readonly property var slot: presetIndex >= 0 ? presets[presetIndex] : slots[slotIndex]

    function selectSlot(i) {
        if (erasing) {
            eraserIndex = i
            eraserPreset = -1
        } else {
            brushIndex = i
            brushPreset = -1
        }
    }
    function selectPreset(i) {
        if (erasing) eraserPreset = i
        else brushPreset = i
    }
    // Changes the brush in use: a slot's change is saved, a preset's is not.
    function updateSlot(changes) {
        if (presetIndex >= 0) {
            const list = presets.slice()
            list[presetIndex] = Object.assign({}, list[presetIndex], changes)
            if (erasing) eraserPresets = list
            else brushPresets = list
            return
        }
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
    function setPalettes(list, active) {
        palettes = list
        activePalette = Math.max(0, Math.min(active, list.length - 1))
        settings.palettes = JSON.stringify(list)
        settings.activePalette = activePalette
    }
    function setSwatch(i, c) {
        setPalettes(Palettes.setColor(palettes, activePalette, i, c), activePalette)
    }
    function addPalette() {
        const list = Palettes.add(palettes)
        if (list.length > palettes.length)
            setPalettes(list, list.length - 1) // the new one is active
    }
    function deletePalette(i) {
        const active = Palettes.activeAfterRemove(activePalette, i, Math.max(1, palettes.length - 1))
        setPalettes(Palettes.remove(palettes, i), active)
    }
    function renamePalette(i, name) {
        setPalettes(Palettes.rename(palettes, i, name), activePalette)
    }
    function setActivePalette(i) {
        setPalettes(palettes, i)
    }
    function save() {
        saveThen(null)
    }
    // Saves, then runs `then` (if given) once the drawing is safely saved.
    // A drawing never saved by Wascawy asks for a file name first.
    property var afterSave: null
    function saveThen(then) {
        if (canvas.savePath.toString() === "") {
            afterSave = then
            saveDialog.open()
        } else if (canvas.saveAs(canvas.savePath) && then) {
            then()
        }
    }
    // Runs `action` (new, open, quit), first offering to save unsaved
    // changes: Save, Don't Save or Cancel.
    property var afterUnsaved: null
    function confirmUnsaved(action) {
        if (!canvas.modified) {
            action()
            return
        }
        afterUnsaved = action
        unsavedDialog.open()
    }
    property bool quitting: false
    function quit() {
        confirmUnsaved(() => { app.quitting = true; app.close() })
    }
    onClosing: close => {
        if (!quitting && canvas.modified) {
            close.accepted = false
            quit()
        }
    }

    // Pins: the selected one is shared by the Layers panel and the keys.
    property int selectedPin: 0
    function goToPin(i) {
        if (canvas.pins.length === 0)
            return
        selectedPin = Math.max(0, Math.min(canvas.pins.length - 1, i))
        canvas.goToPin(selectedPin)
    }
    function newPin() {
        canvas.addPin()
        selectedPin = Math.max(0, canvas.pins.length - 1)
    }

    Settings {
        id: settings
        category: "pens"
        property string brushes: ""
        property string erasers: ""
        property string swatches: "" // before palettes: one list of 16
        property string palettes: ""
        property int activePalette: 0
        property string color: "#000000"
        property real panelSize: 1
    }
    // Panel visibility (Window menu), kept between runs.
    Settings {
        id: layout
        category: "layout"
        property bool colorPanel: true
        property bool brushPanel: true
        property bool layerPanel: true
        property bool toolbar: true
        // The see-through window's opacity (Mischief's default isn't known).
        property real windowOpacity: 0.7
    }
    // Preferences (Cmd+K), kept between runs; see PreferencesDialog.qml.
    Settings {
        id: prefs
        category: "preferences"
        property int cursor: 3 // system arrow, Mischief's default
        property int smoothing: 0
        property bool scaleBrushWithZoom: false
        // The pen pressure curve's points as JSON, flat x, y pairs; ""
        // for the straight line (docs/pressure-curves.md).
        property string pressureCurve: ""
    }
    // The saved pressure curve's points; [] (the straight line) if there
    // are none or the setting is damaged.
    readonly property var pressureCurvePoints: {
        try {
            const v = prefs.pressureCurve === "" ? [] : JSON.parse(prefs.pressureCurve)
            return Array.isArray(v) && v.length % 2 === 0 && v.every(n => typeof n === "number" && isFinite(n)) ? v : []
        } catch (e) {
            return []
        }
    }
    // File ▸ Open Recent: up to five files, most recent first.
    Settings {
        id: recent
        category: "files"
        property string recent: "[]"
    }
    readonly property int maxRecent: 5
    property var recentFiles: {
        try {
            const list = JSON.parse(recent.recent)
            return Array.isArray(list) ? list.filter(f => typeof f === "string") : []
        } catch (e) {
            return []
        }
    }
    function noteRecent(url) {
        const u = url.toString()
        if (u === "")
            return
        recent.recent = JSON.stringify([u].concat(recentFiles.filter(f => f !== u)).slice(0, maxRecent))
    }
    function clearRecent() {
        recent.recent = "[]"
    }

    // Edit ▸ Restore Defaults (Mischief's PreferenceMgr::reset).
    function restoreBrushes() {
        brushSlots = Presets.brushes.slice()
        eraserSlots = Presets.erasers.slice()
        brushIndex = 0
        eraserIndex = 0
        brushPresets = Presets.presets.slice()
        eraserPresets = Presets.presets.slice()
        brushPreset = -1
        eraserPreset = -1
        settings.brushes = ""
        settings.erasers = ""
    }
    // Window ▸ Restore Layout: interface on, every panel shown, back in
    // its corner at its default form (reloading the panels resets them).
    function restoreLayout() {
        panelsVisible = true
        layout.colorPanel = true
        layout.brushPanel = true
        layout.layerPanel = true
        layout.toolbar = true
        reloadPanels()
    }
    // All: brushes and layout, plus the pen (black brush) and tool. The
    // palettes are the user's own colours, so they stay.
    function restoreAll() {
        restoreBrushes()
        restoreLayout()
        erasing = false
        penColor = "black"
        canvas.mode = 0
    }

    // Brush keys from Mischief's shortcut sheet: [ / X and ] / C change
    // the width by a pixel (_hotkeyDecrease/IncreasePenWidth), 1–9 and 0
    // set the opacity to 10–90% and 100% (_hotkeyPenOpacity0..9).
    function stepBrushSize(delta) {
        setMaxSize(Math.max(1, Math.min(200, Math.round(slot.size) + delta)))
    }

    Component.onCompleted: {
        installMenus()
        try {
            if (settings.brushes) brushSlots = JSON.parse(settings.brushes)
            if (settings.erasers) eraserSlots = JSON.parse(settings.erasers)
            if (settings.palettes || settings.swatches)
                setPalettes(Palettes.load(settings.palettes, settings.swatches), settings.activePalette)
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
        cursorStyle: prefs.cursor
        smoothing: prefs.smoothing
        scaleBrushWithZoom: prefs.scaleBrushWithZoom
        pressureCurve: app.pressureCurvePoints
        playbackDuration: playbackPrefs.duration
        playbackFollow: playbackPrefs.follow
        onColorPicked: c => { app.penColor = c; app.erasing = false }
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
        onPressed: {
            app.flyoutAnchor = null
            // A button's tooltip goes away as drawing starts: a pen or
            // finger never moves the mouse off the button. (Buttons share
            // the one attached ToolTip; it stays closed until a hover.)
            ToolTip.toolTip.close()
        }
        onFileUsed: url => app.noteRecent(url)
        Component.onCompleted: {
            if (initialFile.toString() !== "")
                open(initialFile)
            fileOpener.setReady()
        }
    }
    // Files opened from Finder (double-click, Open With, the Dock icon).
    Connections {
        target: fileOpener
        function onRequested(url) { app.confirmUnsaved(() => canvas.open(url)) }
    }

    // The selection's outline (black dashes over white, visible on any
    // drawing), with corner handles while it's moved.
    Shape {
        id: selectionOutline
        anchors.fill: canvas
        visible: canvas.selection.length === 4
        readonly property var ring: canvas.selection.length === 4
            ? canvas.selection.concat([canvas.selection[0]]) : []
        ShapePath {
            strokeColor: "white"
            strokeWidth: 1
            fillColor: "transparent"
            PathPolyline { path: selectionOutline.ring }
        }
        ShapePath {
            strokeColor: "black"
            strokeWidth: 1
            fillColor: "transparent"
            strokeStyle: ShapePath.DashLine
            dashPattern: [4, 4]
            PathPolyline { path: selectionOutline.ring }
        }
    }
    Repeater {
        model: canvas.movingSelection ? canvas.selection : []
        Rectangle {
            required property var modelData
            x: modelData.x - width / 2
            y: modelData.y - height / 2
            width: 8
            height: 8
            color: "white"
            border.color: "black"
        }
    }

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

    // The panels, loaded from the app or, in dev mode, from the source tree.
    function panelsUrl() {
        return devQmlDir !== "" ? "file://" + devQmlDir + "/Panels.qml" : Qt.resolvedUrl("Panels.qml")
    }
    Loader {
        id: panels
        anchors.fill: parent
        visible: !canvas.playback
        Component.onCompleted: setSource(app.panelsUrl(), { app: app, canvas: canvas })
    }
    function reloadPanels() {
        flyoutAnchor = null
        panels.source = ""
        if (devReload)
            devReload.clearCache()
        panels.setSource(panelsUrl(), { app: app, canvas: canvas })
    }
    Connections {
        target: devReload
        enabled: devReload !== null
        function onChanged() {
            app.reloadPanels()
            console.info("panels reloaded")
        }
    }

    // ---- Playback (Window ▸ Play Back Drawing) ----
    // The drawing redrawn as it was made, over the canvas; its controls
    // are in PlaybackControls.qml, its length is kept between runs.
    Settings {
        id: playbackPrefs
        category: "playback"
        property real duration: 30
        property bool follow: true
    }
    PlaybackControls {
        id: playbackControls
        anchors.fill: parent
        canvas: canvas
        uiScale: app.uiScale
        onLengthChosen: seconds => playbackPrefs.duration = seconds
        onFollowChosen: follow => playbackPrefs.follow = follow
    }
    function togglePlayback() {
        if (canvas.playback)
            canvas.stopPlayback()
        else if (canvas.startPlayback())
            canvas.playing = true
    }
    Shortcut { sequence: "Space"; enabled: canvas.playback; onActivated: canvas.playing = !canvas.playing }
    Shortcut { sequence: "Esc"; enabled: canvas.playback && !playbackControls.menuOpen; onActivated: canvas.stopPlayback() }
    // Playback fills the screen on desktops (phones and tablets are full
    // screen already), and the window goes back as it was after.
    readonly property bool desktop: ["osx", "windows", "linux"].indexOf(Qt.platform.os) >= 0
    property int visibilityBeforePlayback: -1 // -1: playback didn't change it
    property bool wasPlayback: false
    Connections {
        target: canvas
        function onPlaybackChanged() {
            if (canvas.playback === app.wasPlayback)
                return
            app.wasPlayback = canvas.playback
            if (canvas.playback) {
                ToolTip.toolTip.close()
                app.flyoutAnchor = null
                if (app.desktop && app.visibility !== Window.FullScreen) {
                    app.visibilityBeforePlayback = app.visibility
                    app.showFullScreen()
                }
                return
            }
            if (app.visibilityBeforePlayback === Window.Maximized)
                app.showMaximized()
            else if (app.visibilityBeforePlayback !== -1)
                app.showNormal()
            app.visibilityBeforePlayback = -1
            canvas.forceActiveFocus()
        }
    }

    // ---- Keys and menus ----
    // Laid out like Mischief's menus and shortcut sheet (docs/re-notes.md,
    // "Menus and shortcuts"). "Ctrl" is Cmd on macOS.
    Shortcut { sequence: "B"; onActivated: { canvas.mode = 0; app.erasing = false } }
    Shortcut { sequence: "E"; onActivated: { canvas.mode = 0; app.erasing = true } }
    Shortcut { sequence: "I"; onActivated: canvas.mode = 7 }
    Shortcut { sequence: "U"; onActivated: canvas.mode = 8 }
    Shortcut { sequence: "M"; onActivated: canvas.mode = 9 }
    Shortcut { sequence: "Z"; onActivated: canvas.mode = 1 }
    Shortcut { sequence: "H"; onActivated: canvas.mode = 2 }
    Shortcut { sequence: "R"; onActivated: canvas.mode = 3 }
    // Pins: P new, L next, J previous, Ctrl+L last, Ctrl+J first.
    Shortcut { sequence: "P"; onActivated: app.newPin() }
    Shortcut { sequence: "L"; onActivated: app.goToPin(app.selectedPin + 1) }
    Shortcut { sequence: "J"; onActivated: app.goToPin(app.selectedPin - 1) }
    Shortcut { sequence: "Ctrl+L"; onActivated: app.goToPin(canvas.pins.length - 1) }
    Shortcut { sequence: "Ctrl+J"; onActivated: app.goToPin(0) }
    // Wascawy's earlier key for Reset Canvas View.
    Shortcut { sequence: "Ctrl+0"; onActivated: canvas.resetView() }
    // Zoom in / out, like Mischief's + and − (= is + without Shift).
    Shortcut { sequences: ["+", "="]; onActivated: canvas.zoomStep(true) }
    Shortcut { sequence: "-"; onActivated: canvas.zoomStep(false) }
    Shortcut { sequence: "A"; onActivated: canvas.viewAllPins() }
    Shortcut { sequences: ["[", "X"]; onActivated: app.stepBrushSize(-1) }
    Shortcut { sequences: ["]", "C"]; onActivated: app.stepBrushSize(1) }
    Repeater {
        model: 10
        Item {
            required property int index
            Shortcut { sequence: String(index); onActivated: app.updateSlot({ opacity: index === 0 ? 1 : index / 10 }) }
        }
    }

    // Menu commands. Their shortcuts are registered by the Actions
    // themselves, so they work whether or not a menu bar is shown.
    readonly property bool macOS: Qt.platform.os === "osx"
    Action { id: aboutAction; text: qsTr("About Wascawy"); onTriggered: aboutDialog.open() }
    // On macOS Qt moves this to the application menu (by its text).
    Action {
        id: preferencesAction; text: qsTr("Preferences…"); shortcut: "Ctrl+K"
        onTriggered: preferencesDialog.show(prefs.cursor, prefs.smoothing, prefs.scaleBrushWithZoom, translations.language,
                                            app.pressureCurvePoints)
    }
    Action { id: quitAction; text: qsTr("Quit"); shortcut: StandardKey.Quit; onTriggered: app.quit() }
    Action { id: newAction; text: qsTr("New"); shortcut: StandardKey.New; onTriggered: app.confirmUnsaved(() => canvas.newDocument()) }
    Action { id: openAction; text: qsTr("Open…"); shortcut: StandardKey.Open; onTriggered: app.confirmUnsaved(() => openDialog.open()) }
    Action { id: saveAction; text: qsTr("Save"); shortcut: StandardKey.Save; onTriggered: app.save() }
    Action { id: saveAsAction; text: qsTr("Save As…"); shortcut: StandardKey.SaveAs; onTriggered: saveDialog.open() }
    Action {
        id: saveSelectionAction; text: qsTr("Save Selection As…")
        enabled: canvas.selection.length > 0 && !canvas.movingSelection
        onTriggered: saveSelectionDialog.open()
    }
    Action { id: importAction; text: qsTr("Import Image…"); shortcut: "Ctrl+I"; onTriggered: importDialog.open() }
    Action { id: exportAction; text: qsTr("Export Image…"); shortcut: "Ctrl+E"; onTriggered: exportDialog.show(canvas.exportSize()) }
    Action { id: undoAction; text: qsTr("Undo"); shortcut: StandardKey.Undo; enabled: canvas.canUndo; onTriggered: canvas.undo() }
    Action { id: redoAction; text: qsTr("Redo"); shortcut: StandardKey.Redo; enabled: canvas.canRedo; onTriggered: canvas.redo() }
    Action { id: clearCanvasAction; text: qsTr("Clear Canvas"); onTriggered: canvas.clearCanvas() }
    Action { id: resetViewAction; text: qsTr("Reset Canvas View"); shortcut: "Ctrl+R"; onTriggered: canvas.resetView() }
    Action { id: viewAllAction; text: qsTr("View All Strokes"); shortcut: "Ctrl+Shift+R"; onTriggered: canvas.viewAllStrokes() }
    Action { id: flipCanvasHAction; text: qsTr("Flip Canvas Horizontally"); shortcut: "Ctrl+F"; onTriggered: canvas.flipCanvas(true) }
    Action { id: flipCanvasVAction; text: qsTr("Flip Canvas Vertically"); shortcut: "Ctrl+U"; onTriggered: canvas.flipCanvas(false) }
    Action {
        id: cutAction; text: qsTr("Cut"); shortcut: StandardKey.Cut
        enabled: canvas.selection.length > 0 && !canvas.movingSelection
        onTriggered: canvas.cutSelection()
    }
    Action {
        id: copyAction; text: qsTr("Copy"); shortcut: StandardKey.Copy
        enabled: canvas.selection.length > 0 && !canvas.movingSelection
        onTriggered: canvas.copySelection()
    }
    Action { id: pasteAction; text: qsTr("Paste"); shortcut: StandardKey.Paste; enabled: canvas.canPaste; onTriggered: canvas.pasteSelection() }
    Action {
        id: transformSelectionAction; text: qsTr("Transform Selection"); shortcut: "Ctrl+T"
        enabled: canvas.selection.length > 0 && !canvas.movingSelection
        onTriggered: canvas.transformSelection()
    }
    Action {
        id: deselectAction; text: qsTr("Deselect"); shortcut: "Ctrl+D"
        enabled: canvas.selection.length > 0
        onTriggered: canvas.deselect()
    }
    // Layers. canvas.layers runs top to bottom.
    readonly property bool activeIsTop: canvas.layers.length > 0 && canvas.layers[0].index === canvas.activeLayer
    readonly property bool activeIsBottom: canvas.layers.length > 0
        && canvas.layers[canvas.layers.length - 1].index === canvas.activeLayer
    Action { id: newLayerAction; text: qsTr("New Layer"); shortcut: "Ctrl+Shift+N"; onTriggered: canvas.addLayer() }
    Action { id: deleteLayerAction; text: qsTr("Delete Layer"); enabled: canvas.layers.length > 1; onTriggered: canvas.deleteActiveLayer() }
    Action { id: flipLayerHAction; text: qsTr("Flip Layer Horizontally"); shortcut: "Ctrl+Shift+F"; onTriggered: canvas.flipLayer(true) }
    Action { id: flipLayerVAction; text: qsTr("Flip Layer Vertically"); shortcut: "Ctrl+Shift+U"; onTriggered: canvas.flipLayer(false) }
    Action { id: layerUpAction; text: qsTr("Move Layer Up"); shortcut: "Ctrl+]"; enabled: !app.activeIsTop; onTriggered: canvas.moveActiveLayer(true) }
    Action { id: layerDownAction; text: qsTr("Move Layer Down"); shortcut: "Ctrl+["; enabled: !app.activeIsBottom; onTriggered: canvas.moveActiveLayer(false) }
    Action {
        id: mergeDownAction; text: qsTr("Merge Layer Down"); shortcut: "Ctrl+Shift+E"
        enabled: canvas.layers.length > 1 && !app.activeIsBottom
        onTriggered: canvas.mergeActiveLayerDown()
    }
    Action {
        id: interfaceAction
        text: app.panelsVisible ? qsTr("Hide Interface") : qsTr("Show Interface")
        shortcut: "Tab"
        onTriggered: app.panelsVisible = !app.panelsVisible
    }
    // ⌃⌥⇧⌘P is the key Mischief has for playbackDrawing (it has no
    // command for it); Ctrl+Alt+Shift+P elsewhere.
    Action {
        id: playbackAction
        text: canvas.playback ? qsTr("Stop Playback") : qsTr("Play Back Drawing")
        shortcut: app.macOS ? "Meta+Alt+Shift+Ctrl+P" : "Ctrl+Alt+Shift+P"
        onTriggered: app.togglePlayback()
    }
    ActionGroup { id: panelSizeGroup }
    Action { id: seeThroughAction; text: qsTr("Activate Window Opacity"); shortcut: "Ctrl+W"; checkable: true; checked: app.seeThrough; onTriggered: app.seeThrough = checked }
    Action { id: moreOpaqueAction; text: qsTr("Increase Window Opacity"); shortcut: ">"; enabled: app.seeThrough; onTriggered: app.stepWindowOpacity(0.05) }
    Action { id: lessOpaqueAction; text: qsTr("Decrease Window Opacity"); shortcut: "<"; enabled: app.seeThrough; onTriggered: app.stepWindowOpacity(-0.05) }
    Action { id: restoreLayoutAction; text: qsTr("Restore Layout"); onTriggered: app.restoreLayout() }
    Action { id: colorPanelAction; text: qsTr("Color Panel"); checkable: true; checked: app.showColorPanel; onTriggered: layout.colorPanel = checked }
    Action { id: brushPanelAction; text: qsTr("Brush Panel"); checkable: true; checked: app.showBrushPanel; onTriggered: layout.brushPanel = checked }
    Action { id: layerPanelAction; text: qsTr("Layer Panel"); checkable: true; checked: app.showLayerPanel; onTriggered: layout.layerPanel = checked }
    Action { id: toolbarAction; text: qsTr("Toolbar"); checkable: true; checked: app.showToolbar; onTriggered: layout.toolbar = checked }
    // Help: Wascawy's README stands in for Mischief's help pages.
    readonly property string helpUrl: "https://github.com/wascawy/wascawy#readme"
    Action { id: helpAction; text: qsTr("Wascawy Help"); shortcut: StandardKey.HelpContents; onTriggered: Qt.openUrlExternally(app.helpUrl) }
    Action { id: shortcutsAction; text: qsTr("Shortcut Keys"); onTriggered: shortcutSheet.open() }
    Action { id: licencesAction; text: qsTr("Licenses"); onTriggered: licenceSheet.open() }

    // The menus: the native menu bar on macOS (Qt 6.8+). Elsewhere (Qt has
    // no native menu bar on Linux or Windows, and none at all on phones and
    // tablets) the same menus open from a menu button, as GNOME apps do:
    // the tool strip's top button, F10, or a corner button while the tool
    // strip is hidden (Panels.qml). WASCAWY_MENU_BUTTON=1 shows the button
    // on macOS too, for testing. They use the Fusion style with the
    // desktop's colours (SystemPalette, so they follow light/dark). The
    // palette is set on each menu: the window's palette comes from the
    // Basic style (pure black in dark mode), and menus are popups that
    // don't inherit their parent's. Text colours are set per state so
    // disabled items are greyed out.
    readonly property bool useMenuButton: !macOS || forceMenuButton
    // Panel Size enlarges the button's menus too, for fingers.
    readonly property real menuScale: useMenuButton ? uiScale : 1
    readonly property font menuFont: {
        const f = Qt.application.font
        return f.pixelSize > 0
            ? Qt.font({ family: f.family, pixelSize: Math.round(f.pixelSize * menuScale) })
            : Qt.font({ family: f.family, pointSize: f.pointSize * menuScale })
    }
    SystemPalette { id: systemPalette }
    SystemPalette { id: disabledPalette; colorGroup: SystemPalette.Disabled }
    component SystemMenuBar: Fusion.MenuBar {
        palette {
            window: systemPalette.window
            button: systemPalette.button
            highlight: systemPalette.highlight; highlightedText: systemPalette.highlightedText
            light: systemPalette.light; midlight: systemPalette.midlight; mid: systemPalette.mid
            dark: systemPalette.dark; shadow: systemPalette.shadow
            // Text colours per state; set for all states at once, the
            // disabled colour could be overwritten.
            active { windowText: systemPalette.windowText; text: systemPalette.text; buttonText: systemPalette.buttonText }
            inactive { windowText: systemPalette.windowText; text: systemPalette.text; buttonText: systemPalette.buttonText }
            disabled { windowText: disabledPalette.windowText; text: disabledPalette.text; buttonText: disabledPalette.buttonText }
        }
    }
    // Fusion's menu background (outline and faint shadow in its colours),
    // with rounded corners. The padding keeps the square highlight of the
    // first and last items inside them.
    component SystemMenu: Fusion.Menu {
        id: systemMenu
        padding: 4
        // Only for the button's menus: macOS's native menus keep theirs.
        Binding on font { when: app.useMenuButton; value: app.menuFont }
        delegate: SystemMenuItem {} // for items made from Actions
        background: Rectangle {
            implicitWidth: 200 * app.menuScale
            implicitHeight: 20
            radius: 6
            color: systemMenu.palette.base
            border.color: Qt.darker(systemMenu.palette.window, 1.4)
            Rectangle {
                z: -1
                x: 1; y: 1
                width: parent.width
                height: parent.height
                radius: parent.radius
                color: systemMenu.palette.shadow
                opacity: 0.2
            }
        }
        palette {
            window: systemPalette.window
            base: systemPalette.base
            button: systemPalette.button
            highlight: systemPalette.highlight; highlightedText: systemPalette.highlightedText
            light: systemPalette.light; midlight: systemPalette.midlight; mid: systemPalette.mid
            dark: systemPalette.dark; shadow: systemPalette.shadow
            // Text colours per state; set for all states at once, the
            // disabled colour could be overwritten.
            active { windowText: systemPalette.windowText; text: systemPalette.text; buttonText: systemPalette.buttonText }
            inactive { windowText: systemPalette.windowText; text: systemPalette.text; buttonText: systemPalette.buttonText }
            disabled { windowText: disabledPalette.windowText; text: disabledPalette.text; buttonText: disabledPalette.buttonText }
        }
    }
    // Fusion's menu item with a rounded highlight.
    component SystemMenuItem: Fusion.MenuItem {
        id: systemMenuItem
        background: Rectangle {
            implicitWidth: 200 * app.menuScale
            implicitHeight: 20 * app.menuScale
            radius: 4
            color: systemMenuItem.palette.highlight
            visible: systemMenuItem.down || systemMenuItem.highlighted
        }
    }
    menuBar: SystemMenuBar { id: systemMenuBar; visible: !app.useMenuButton }
    // The menu button's menu: the five menus as submenus. Submenus cascade
    // on desktops and open over the menu on phones and tablets (Qt's
    // default for each platform).
    SystemMenu {
        id: mainMenu
        property real closedAt: 0
        onClosed: closedAt = Date.now()
    }
    function installMenus() {
        for (const m of [fileMenu, editMenu, layersMenu, windowMenu, helpMenu]) {
            if (app.useMenuButton)
                mainMenu.addMenu(m)
            else
                systemMenuBar.addMenu(m)
        }
    }
    // Opens the menu beside `button` (or the current menu button), on the
    // side away from the window edge it's nearest.
    function openMainMenu(button) {
        // A press on the button while the menu is open closes it (a press
        // outside); the click that follows shouldn't open it again.
        if (Date.now() - mainMenu.closedAt < 300)
            return
        const b = button || (panels.item ? panels.item.menuButton : null)
        if (!b) {
            mainMenu.popup()
            return
        }
        const tl = b.mapToItem(app.contentItem, 0, 0)
        const br = b.mapToItem(app.contentItem, b.width, b.height)
        const rightSide = tl.x + br.x > app.width
        mainMenu.popup(rightSide ? tl.x - mainMenu.width - 4 : br.x + 4, tl.y)
    }
    Shortcut { sequence: "F10"; enabled: app.useMenuButton; onActivated: app.openMainMenu(null) }
    SystemMenu {
        id: fileMenu
        title: qsTr("File")
        SystemMenuItem { action: newAction }
        SystemMenuItem { action: openAction }
        SystemMenu {
            id: recentMenu
            title: qsTr("Open Recent")
            enabled: app.recentFiles.length > 0
            Instantiator {
                model: app.recentFiles
                delegate: SystemMenuItem {
                    required property string modelData
                    text: canvas.fileLabel(modelData)
                    onTriggered: app.confirmUnsaved(() => canvas.open(modelData))
                }
                onObjectAdded: (index, object) => recentMenu.insertItem(index, object)
                onObjectRemoved: (index, object) => recentMenu.removeItem(object)
            }
            Fusion.MenuSeparator {}
            SystemMenuItem { text: qsTr("Clear Menu"); onTriggered: app.clearRecent() }
        }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: saveAction }
        SystemMenuItem { action: saveAsAction }
        SystemMenuItem { action: saveSelectionAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: importAction }
        SystemMenuItem { action: exportAction }
        // Quit ends the File menu, except on macOS, which has it in the
        // application menu. Added here because macOS's native menus
        // ignore `visible: false` on separators.
        Component.onCompleted: {
            if (!app.macOS) {
                fileMenu.addItem(menuSeparator.createObject(fileMenu))
                fileMenu.addAction(quitAction)
            }
        }
    }
    SystemMenu {
        id: editMenu
        title: qsTr("Edit")
        SystemMenuItem { action: undoAction }
        SystemMenuItem { action: redoAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: clearCanvasAction }
        SystemMenuItem { action: resetViewAction }
        SystemMenuItem { action: viewAllAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: flipCanvasHAction }
        SystemMenuItem { action: flipCanvasVAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: deselectAction }
        SystemMenuItem { action: cutAction }
        SystemMenuItem { action: copyAction }
        SystemMenuItem { action: pasteAction }
        SystemMenuItem { action: transformSelectionAction }
        Fusion.MenuSeparator {}
        SystemMenu {
            title: qsTr("Restore Defaults")
            SystemMenuItem { text: qsTr("Brushes"); onTriggered: app.restoreBrushes() }
            // Wascawy has no paper settings yet.
            SystemMenuItem { text: qsTr("Paper"); enabled: false }
            SystemMenuItem { text: qsTr("Layout"); onTriggered: app.restoreLayout() }
            SystemMenuItem { text: qsTr("All"); onTriggered: app.restoreAll() }
        }
        // Mischief's application-menu item; on Linux it ends the Edit
        // menu, and on macOS Qt moves it to the application menu.
        Fusion.MenuSeparator {}
        SystemMenuItem { action: preferencesAction }
    }
    SystemMenu {
        id: layersMenu
        title: qsTr("Layers")
        SystemMenuItem { action: newLayerAction }
        SystemMenuItem { action: deleteLayerAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: flipLayerHAction }
        SystemMenuItem { action: flipLayerVAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: layerUpAction }
        SystemMenuItem { action: layerDownAction }
        SystemMenuItem { action: mergeDownAction }
    }
    SystemMenu {
        id: windowMenu
        title: qsTr("Window")
        SystemMenuItem { action: playbackAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: seeThroughAction }
        SystemMenuItem { action: moreOpaqueAction }
        SystemMenuItem { action: lessOpaqueAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: interfaceAction }
        SystemMenuItem { action: restoreLayoutAction }
        Fusion.MenuSeparator {}
        SystemMenuItem { action: colorPanelAction }
        SystemMenuItem { action: brushPanelAction }
        SystemMenuItem { action: layerPanelAction }
        SystemMenuItem { action: toolbarAction }
        Fusion.MenuSeparator {}
        SystemMenu {
            title: qsTr("Panel Size")
            Action { text: qsTr("Small (like Mischief)"); checkable: true; ActionGroup.group: panelSizeGroup; checked: app.uiScale === 1; onTriggered: settings.panelSize = 1 }
            Action { text: qsTr("Medium"); checkable: true; ActionGroup.group: panelSizeGroup; checked: app.uiScale === 1.5; onTriggered: settings.panelSize = 1.5 }
            Action { text: qsTr("Large"); checkable: true; ActionGroup.group: panelSizeGroup; checked: app.uiScale === 2; onTriggered: settings.panelSize = 2 }
        }
    }
    SystemMenu {
        id: helpMenu
        title: qsTr("Help")
        SystemMenuItem { action: helpAction }
        SystemMenuItem { action: shortcutsAction }
        SystemMenuItem { action: licencesAction }
        // On macOS About moves to the application menu.
        SystemMenuItem { action: aboutAction }
    }

    Component { id: menuSeparator; Fusion.MenuSeparator {} }

    // Message dialogs are application-modal: on macOS 26 Qt draws its own
    // dialog instead of a native alert for window-modal ones.
    // Mischief asks "Save changes to the canvas?" with Yes, No and Cancel.
    MessageDialog {
        id: unsavedDialog
        modality: Qt.ApplicationModal
        title: qsTr("Save Changes")
        text: qsTr("Save changes to “%1”?").arg(app.docName)
        buttons: MessageDialog.Yes | MessageDialog.No | MessageDialog.Cancel
        onButtonClicked: (button, role) => {
            const action = app.afterUnsaved
            app.afterUnsaved = null
            if (button === MessageDialog.Yes)
                app.saveThen(action)
            else if (button === MessageDialog.No)
                action()
        }
    }
    MessageDialog {
        id: aboutDialog
        modality: Qt.ApplicationModal
        title: qsTr("About Wascawy")
        //: %1 is the version, %2 the build number.
        text: qsTr("Wascawy %1 (build %2)").arg(Qt.application.version).arg(appBuild)
        informativeText: [
            qsTr("A drawing app that opens and saves Mischief (.art) files."),
            qsTr("Licensed under the Mozilla Public License 2.0."),
            qsTr("The .art decompressor and layout come from m1el's mischief-re (MIT). "
                 + "Panels use Roboto (Apache 2.0). Built with Qt (LGPL 3). "
                 + "Help ▸ Licenses lists everything Wascawy is built with and its licenses."),
            qsTr("Provided as is, without warranty of any kind."),
            qsTr("Mischief is a trademark of Foundry. Wascawy is not affiliated "
                 + "with Foundry and uses none of Mischief's code or assets.")
        ].join("\n\n")
        buttons: MessageDialog.Ok
    }

    ShortcutSheet { id: shortcutSheet; macOS: app.macOS; menuButton: app.useMenuButton; playbackKey: playbackAction.shortcut }
    LicenceSheet { id: licenceSheet }
    property size exportPixels
    PreferencesDialog {
        id: preferencesDialog
        languages: translations.languages
        onAccepted: (cursor, smoothing, scale, language, curve) => {
            prefs.cursor = cursor
            prefs.smoothing = smoothing
            prefs.scaleBrushWithZoom = scale
            // The straight line is saved as the default, "".
            const straight = curve.length === 4 && curve[0] === 0 && curve[1] === 0 && curve[2] === 1 && curve[3] === 1
            prefs.pressureCurve = straight ? "" : JSON.stringify(curve)
            // Switches the UI's language at once (translations.cpp).
            translations.language = language
        }
    }
    ExportDialog {
        id: exportDialog
        onAccepted: (w, h) => { app.exportPixels = Qt.size(w, h); exportFileDialog.open() }
    }
    // The image's name defaults to the drawing's.
    function baseName() {
        const n = app.docName
        return n.toLowerCase().endsWith(".art") ? n.slice(0, -4) : n
    }
    FileDialog {
        id: exportFileDialog
        title: qsTr("Export Image")
        fileMode: FileDialog.SaveFile
        //: File types; keep the patterns in brackets as they are.
        nameFilters: [qsTr("PNG image (*.png)"), qsTr("JPEG image (*.jpg *.jpeg)")]
        defaultSuffix: selectedNameFilter.index === 1 ? "jpg" : "png"
        currentFile: app.baseName() + ".png"
        onAccepted: canvas.exportImage(selectedFile, app.exportPixels.width, app.exportPixels.height)
    }
    FileDialog {
        id: saveSelectionDialog
        title: qsTr("Save Selection As")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "art"
        currentFile: app.baseName() + ".art"
        nameFilters: [qsTr("Mischief drawings (*.art)")]
        onAccepted: canvas.saveSelectionAs(selectedFile)
    }

    FileDialog {
        id: importDialog
        title: qsTr("Import Image")
        nameFilters: [qsTr("Images (*.png *.jpg *.jpeg)")]
        onAccepted: canvas.importImage(selectedFile)
    }

    FileDialog {
        id: openDialog
        // Android's picker filters by MIME type: Qt turns *.art into
        // application/octet-stream, but Android files .art as image/x-jg,
        // so every drawing would be greyed out. Offer all files there.
        nameFilters: Qt.platform.os === "android" ? [] : [qsTr("Mischief drawings (*.art)")]
        onAccepted: canvas.open(selectedFile)
    }
    FileDialog {
        id: saveDialog
        fileMode: FileDialog.SaveFile
        defaultSuffix: "art"
        // iPadOS's picker saves under the suggested name ("Untitled"
        // otherwise): with .art it keeps the extension.
        currentFile: app.baseName() + ".art"
        nameFilters: [qsTr("Mischief drawings (*.art)")]
        onAccepted: {
            const then = app.afterSave
            app.afterSave = null
            if (canvas.saveAs(selectedFile) && then)
                then()
        }
        onRejected: app.afterSave = null
    }
}
