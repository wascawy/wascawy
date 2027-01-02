// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// The drawing canvas: owns the document editor (Rust), turns pen, mouse
// and trackpad input into strokes and view changes, and hands snapshots of
// the scene to SceneRenderer on the render thread.
//
// Input: in draw mode the pen or left button draws; in zoom, pan and rotate
// modes it changes the view. Middle button or Space + drag always pans,
// two-finger scroll pans, pinch or Ctrl/Cmd + scroll zooms. On touch
// screens one finger acts as the mouse; two fingers pan, pinch-zoom and,
// once they've turned a few degrees, rotate.

#include <QElapsedTimer>
#include <QPointF>
#include <QPointer>
#include <QTimer>

#include <array>
#include <map>
#include <optional>
#include <vector>
#include <QQuickRhiItem>
#include <QUrl>
#include <QVariant>

#include "scenerenderer.h"

class QTabletEvent;
class QVariantAnimation;

class DocCanvas : public QQuickRhiItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QString status READ status NOTIFY statusChanged)
    Q_PROPERTY(QString documentName READ documentName NOTIFY savePathChanged)
    Q_PROPERTY(QUrl savePath READ savePath NOTIFY savePathChanged)
    Q_PROPERTY(bool canUndo READ canUndo NOTIFY documentChanged)
    Q_PROPERTY(bool canRedo READ canRedo NOTIFY documentChanged)
    Q_PROPERTY(bool modified READ modified NOTIFY documentChanged)
    // Layers, top first: [{index, name, visible, opacity}].
    Q_PROPERTY(QVariantList layers READ layers NOTIFY documentChanged)
    Q_PROPERTY(int activeLayer READ activeLayer WRITE setActiveLayer NOTIFY documentChanged)
    // Saved views: [{name}].
    Q_PROPERTY(QVariantList pins READ pins NOTIFY documentChanged)
    // Bumped when layer thumbnails change; see thumbnailUrl().
    Q_PROPERTY(int thumbRevision READ thumbRevision NOTIFY thumbnailsChanged)
    // Pen for new strokes: {kind (0 marker, 1 pencil, 2 chisel), color,
    // size (screen px), sizeMin, opacity, opacityMin (pressure
    // sensitivities, 0 none .. 1 full), noise, eraser}.
    Q_PROPERTY(QVariantMap tool READ tool WRITE setTool NOTIFY toolChanged)
    // What the pen or left button does: 0 draw, 1 zoom, 2 pan, 3 rotate the
    // view; 4 scale, 5 move, 6 rotate the active layer; 7 pick a colour;
    // 8 draw shapes (see shapeKind); 9 select (see selection).
    Q_PROPERTY(int mode READ mode WRITE setMode NOTIFY modeChanged)
    Q_PROPERTY(qreal zoom READ zoom NOTIFY viewChanged)
    // The shape tool's shape: 0 line, 1 rectangle, 2 ellipse, 3 polyline,
    // 4 polygon. Lines, rectangles (corner to corner) and ellipses (from the
    // centre) are dragged, Shift keeping them square; polylines and polygons
    // take a point per click, finished with a double-click or Return
    // (Escape cancels). A rectangle or ellipse stays editable after it's
    // drawn, as in Mischief: it takes the selection's handles (move, scale,
    // rotate) until a press elsewhere, Return or Escape, or another command
    // commits it.
    Q_PROPERTY(int shapeKind READ shapeKind WRITE setShapeKind NOTIFY shapeKindChanged)
    // The selection (select mode): its corners in item coordinates, empty
    // if none. Drag a rectangle to select (Shift: square); drag inside it to
    // move it, a corner to scale it (Shift: keeping its shape), or just
    // outside a corner to rotate it; Return or a press elsewhere finishes.
    Q_PROPERTY(QVariantList selection READ selection NOTIFY selectionChanged)
    // Whether the selection is being moved, or a shape is still editable
    // (its handles show).
    Q_PROPERTY(bool movingSelection READ movingSelection NOTIFY selectionChanged)
    Q_PROPERTY(bool canPaste READ canPaste NOTIFY selectionChanged)
    // Preferences, as in Mischief's dialog. Cursor while drawing (brush and
    // shapes): 0 brush size (a circle the pen's size), 1 crosshair, 2 none,
    // 3 system arrow.
    Q_PROPERTY(int cursorStyle READ cursorStyle WRITE setCursorStyle NOTIFY preferencesChanged)
    // Freehand curve smoothing: 0 default, 1 smooth, 2 smoother, 3 smoothest
    // (4, 8, 16 or 24 curve-fit passes, as Mischief's gfxSetCanvasAttrs).
    Q_PROPERTY(int smoothing READ smoothing WRITE setSmoothing NOTIFY preferencesChanged)
    // Scale brush width with canvas zoom: the pen's sizes follow the zoom
    // from when this was turned on (or the drawing opened), kept within
    // 2–128 px (Mischief's BrushPresets::getBrush).
    Q_PROPERTY(bool scaleBrushWithZoom READ scaleBrushWithZoom WRITE setScaleBrushWithZoom NOTIFY preferencesChanged)
    // Pen pressure curve: control points as a flat list x0, y0, x1, y1, ...
    // (made valid by the engine; empty is the straight line). Applied to
    // pen pressure only, before strokes are recorded, so documents hold
    // the mapped pressure (docs/pressure-curves.md).
    Q_PROPERTY(QVariantList pressureCurve READ pressureCurve WRITE setPressureCurve NOTIFY preferencesChanged)
    // Playback: the drawing shown as it was after its first `playbackBeat`
    // of `playbackBeats` visible steps (see wascawy_engine::playback).
    // Presses only move the view meanwhile, and any edit ends it.
    Q_PROPERTY(bool playback READ playback NOTIFY playbackChanged)
    Q_PROPERTY(int playbackBeats READ playbackBeats NOTIFY playbackChanged)
    Q_PROPERTY(int playbackBeat READ playbackBeat WRITE setPlaybackBeat NOTIFY playbackTimeChanged)
    // Its length in seconds (lead-in on blank paper, the drawing, a hold on
    // the finished piece), the time shown (seconds from the start), and
    // whether it's playing. Playing follows the clock: slow frames skip
    // ahead rather than stretch it. It stops at the end; playing from the
    // end starts again.
    Q_PROPERTY(qreal playbackDuration READ playbackDuration WRITE setPlaybackDuration NOTIFY playbackChanged)
    Q_PROPERTY(qreal playbackTime READ playbackTime WRITE setPlaybackTime NOTIFY playbackTimeChanged)
    Q_PROPERTY(bool playing READ playing WRITE setPlaying NOTIFY playbackChanged)
    // The camera: following the artist (the view each stroke was drawn
    // in), or the whole drawing.
    Q_PROPERTY(bool playbackFollow READ playbackFollow WRITE setPlaybackFollow NOTIFY playbackChanged)

public:
    DocCanvas();
    ~DocCanvas() override;

    QString status() const { return m_status; }
    // The file's name, or "" for a new drawing (QML shows "Untitled", so it
    // follows the UI's language).
    QString documentName() const { return m_name; }
    QUrl savePath() const { return m_savePath; }
    bool canUndo() const;
    bool canRedo() const;
    bool modified() const { return m_modified; }
    QVariantList layers() const;
    int activeLayer() const;
    void setActiveLayer(int layer);
    QVariantList pins() const;
    QVariantMap tool() const { return m_tool; }
    void setTool(const QVariantMap &tool);
    int mode() const { return m_mode; }
    int shapeKind() const { return m_shapeKind; }
    void setShapeKind(int kind);
    void setMode(int mode);
    qreal zoom() const { return view().uniformScale(); }

    QVariantList selection() const;
    bool movingSelection() const { return m_moving || m_shapePending; }
    bool canPaste() const;
    int cursorStyle() const { return m_cursorStyle; }
    void setCursorStyle(int style);
    int smoothing() const { return m_smoothing; }
    void setSmoothing(int level);
    bool scaleBrushWithZoom() const { return m_scaleBrush; }
    void setScaleBrushWithZoom(bool on);
    QVariantList pressureCurve() const { return m_pressureCurve; }
    void setPressureCurve(const QVariantList &points);
    bool playback() const { return m_playback.has_value(); }
    int playbackBeats() const;
    int playbackBeat() const { return m_playbackBeat; }
    void setPlaybackBeat(int beat);
    qreal playbackDuration() const { return m_playbackDuration; }
    void setPlaybackDuration(qreal seconds);
    qreal playbackTime() const { return m_playbackTime; }
    bool playbackFollow() const { return m_playbackFollow; }
    void setPlaybackFollow(bool on);
    void setPlaybackTime(qreal seconds);
    bool playing() const { return m_playTimer && m_playTimer->isActive(); }
    void setPlaying(bool on);
    // Playback lengths allowed, in seconds.
    static constexpr qreal kMinPlaybackDuration = 5, kMaxPlaybackDuration = 600;

    int thumbRevision() const { return m_thumbRevision; }
    // image://thumb URL of a layer's thumbnail (changes when it does).
    Q_INVOKABLE QString thumbnailUrl(int layer) const;

    Q_INVOKABLE void newDocument();
    Q_INVOKABLE void open(const QUrl &url);
    // Saves to `url` and remembers it for later saves.
    Q_INVOKABLE bool saveAs(const QUrl &url);
    Q_INVOKABLE void undo();
    Q_INVOKABLE void redo();
    Q_INVOKABLE void resetView();
    // A file's name for menus (Open Recent). Android's content:// URIs end
    // in a document ID, so the name is asked of Android (Qt's content file
    // engine does that for QFileInfo::fileName).
    Q_INVOKABLE QString fileLabel(const QUrl &url) const;
    // Mischief's Flip Canvas: mirrors the view about the window centre.
    Q_INVOKABLE void flipCanvas(bool horizontally);
    // Mischief's + / − keys: zoom ×1.5 or ×⅔ about the window centre.
    Q_INVOKABLE void zoomStep(bool in);
    // Mischief's View All Strokes: fits the visible layers' drawing to the
    // window, keeping the rotation.
    Q_INVOKABLE void viewAllStrokes();
    // Mischief's A key: fits the pins' places (the points they centre) to
    // the window.
    Q_INVOKABLE void viewAllPins();
    Q_INVOKABLE void addLayer();
    Q_INVOKABLE void setLayerVisible(int layer, bool visible);
    Q_INVOKABLE void setLayerOpacity(int layer, qreal opacity);
    Q_INVOKABLE void renameLayer(int layer, const QString &name);
    // Moves the active layer up or down the stack.
    Q_INVOKABLE void moveActiveLayer(bool up);
    Q_INVOKABLE void deleteActiveLayer();
    Q_INVOKABLE void clearActiveLayer();
    Q_INVOKABLE void clearCanvas();
    // Mischief's Flip Layer: mirrors the active layer about the window centre.
    Q_INVOKABLE void flipLayer(bool horizontally);
    Q_INVOKABLE void mergeActiveLayerDown();
    // Selections, as in Mischief: cut and copy need a selection on a
    // visible layer; paste puts the copy on a new layer, centred, and
    // switches to the layer move tool.
    Q_INVOKABLE void cutSelection();
    Q_INVOKABLE void copySelection();
    Q_INVOKABLE void pasteSelection();
    Q_INVOKABLE void deselect();
    // Edit > Transform Selection (Cmd+T): starts moving the selection, as
    // a press inside it does, so its handles show (Mischief:
    // appProcessInitXformSelection). Does nothing without a selection.
    Q_INVOKABLE void transformSelection();
    // File ▸ Save Selection As: what every layer has inside the selection,
    // in place, as a new document (Mischief's _gfxSaveCanvasRegion).
    Q_INVOKABLE bool saveSelectionAs(const QUrl &url);
    // File ▸ Export: the window's size in pixels (the export's default), and
    // the current view rendered at `width` × `height` (the window's view
    // scaled by width ÷ window width) to a PNG or JPEG file.
    Q_INVOKABLE QSize exportSize() const;
    Q_INVOKABLE bool exportImage(const QUrl &url, int width, int height);
    // File ▸ Import Image: a PNG or JPEG on a new layer, centred, with the
    // selection handles to move and scale it (Mischief's place-image mode)
    // until a click outside, Return or Escape.
    Q_INVOKABLE void importImage(const QUrl &url);
    Q_INVOKABLE void goToPin(int index);
    Q_INVOKABLE void addPin();
    Q_INVOKABLE void removePin(int index);
    // Starts playback at the beginning (blank paper), ending whatever was
    // being drawn or moved; false (and a message) if nothing has been
    // drawn. Stops it, showing the drawing as it is, in the view it had.
    Q_INVOKABLE bool startPlayback();
    Q_INVOKABLE void stopPlayback();

signals:
    void statusChanged();
    void savePathChanged();
    void documentChanged();
    void thumbnailsChanged();
    void shapeKindChanged();
    void selectionChanged();
    // The colour picker read `color` from the canvas (as shown).
    void colorPicked(const QColor &color);
    void toolChanged();
    void modeChanged();
    void viewChanged();
    void pressed();
    // A file was opened or saved (for Open Recent).
    void fileUsed(const QUrl &url);
    void preferencesChanged();
    void playbackChanged();
    void playbackTimeChanged();

protected:
    QQuickRhiItemRenderer *createRenderer() override;
    bool event(QEvent *e) override;
    bool eventFilter(QObject *watched, QEvent *e) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;
    void wheelEvent(QWheelEvent *e) override;
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;
    void mouseReleaseEvent(QMouseEvent *e) override;
    void mouseUngrabEvent() override;
    void touchEvent(QTouchEvent *e) override;
    void touchUngrabEvent() override;
    void keyPressEvent(QKeyEvent *e) override;
    void keyReleaseEvent(QKeyEvent *e) override;

private:
    friend class DocCanvasRenderer;
    friend class TestCanvas;
    enum class Phase { Press, Move, Release };
    enum class Drag { None, Draw, Zoom, Pan, Rotate, Layer, Pick, Shape, Select, Selection };
    // A selection's box while it's moved: centre and size in output
    // pixels, angle in radians.
    struct Box
    {
        QPointF centre;
        QSizeF size;
        double angle = 0;
    };
    enum class Handle { Outside, Move, Scale, Rotate };
    void selectPointer(Phase phase, QPointF pos);
    Handle handleAt(QPointF output, QPointF *corner) const;
    // What a press at `p` does to box `b` (both in the same pixels, `unit`
    // output pixels each); `turn`: whether just outside a corner rotates.
    Handle boxHandleAt(const Box &b, QPointF p, double unit, bool turn, QPointF *corner) const;
    // Box `b0` dragged by m_handle from `from` to `to`.
    Box draggedBox(const Box &b0, QPointF from, QPointF to) const;
    // The box's corners in output pixels.
    std::array<QPointF, 4> boxCorners(const Box &b) const;
    // Ends a selection move (keeping it) and drops the selection.
    void finishSelection();
    bool beginSelectionTransform();
    void setSelectionRect(const QRectF &r);
    bool activeLayerVisible() const;
    // Shapes: the shape being drawn, as the bridge takes it (kind, values).
    std::pair<uint8_t, std::vector<float>> shapeNow(QPointF to, float pressure) const;
    void shapePointer(Phase phase, QPointF pos, float pressure);
    void finishPolyline(bool keep);
    // The editable rectangle or ellipse: shows it with m_box, commits it.
    void showPendingShape();
    void finishPendingShape();
    // From its box's pixels (the view it was drawn in) to output pixels now.
    Affine2 shapeToOutput() const;
    // The layer transform for a drag from m_dragStart to `pos` in layer
    // mode (output pixels), and the factor it scales the layer's zoom by.
    Affine2 layerDrag(QPointF pos, double *zoomScale) const;
    void transformLayer(const Affine2 &xf, double zoomScale);
    void pick(QPointF pos);

    Affine2 view() const { return m_user * m_docView; }
    void setView(const Affine2 &v);
    // Moves to view `v` over a moment, as a two-finger gesture would (see
    // ViewGlide), or at once if no gesture gets there. Any other change to
    // the view, or a press, stops it where it is.
    void glideTo(const Affine2 &v);
    void stopGlide();
    QPointF toOutput(QPointF itemPos) const;
    QPointF outputCentre() const;
    void zoomAt(QPointF itemPos, double factor);
    // Keeps the view's scale in Mischief's zoom range, scaling about
    // `about` (output pixels) if it isn't.
    void limitZoom(QPointF about);
    bool fitOutputRect(const QRectF &r);
    // `xf` (output pixels) about the window centre: T(c) · xf · T(−c).
    Affine2 aboutCentre(const Affine2 &xf) const;
    void panBy(QPointF itemDelta);
    void setStatus(const QString &s);
    void setEditor(rust::Box<wy::Editor> editor, const QString &name);
    void applyTool();
    // The pen's sizes after Scale Brush Width with Canvas Zoom: size (px)
    // and pressure sensitivity.
    std::pair<double, double> scaledPen(double size, double sensitivity) const;
    void updateCursor();
    void flashStatus(const QString &s);
    // Renders thumbnails of layers that changed, on a worker thread.
    void updateThumbnails();
    void edited();
    // Pen or mouse: `navigate` forces panning (middle button, Space).
    void pointer(Phase phase, QPointF itemPos, qreal pressure, bool navigate = false);
    // Pen pressure through the pressure curve.
    qreal penPressure(qreal raw) const;
    // A mouse event's pressure: native macOS pressure if there is one
    // (mapped like the pen's when macOS flags it as pen input), else 1.
    qreal mousePressure(const QMouseEvent *e) const;
    bool handleWindowTablet(QTabletEvent *e);
    // Drops the pointer drag under way (a stroke, shape or layer preview)
    // without adding anything, as when a second finger lands.
    void abandonDrag();
    void resetTouch();

    rust::Box<wy::Editor> m_editor;
    quint64 m_editorGeneration = 0; // changes with each new/opened document
    quint64 m_openRequest = 0;      // the latest open(); older results are dropped
    QTimer *m_thumbTimer = nullptr; // thumbnails wait for a pause in editing
    bool m_thumbBusy = false, m_thumbAgain = false;
    std::vector<uint64_t> m_thumbSigs; // signatures the thumbnails show
    std::map<int, int> m_thumbRevs;    // per layer, for the URL
    int m_thumbRevision = 0;
    QString m_status;
    QString m_name;
    QUrl m_savePath;
    bool m_modified = false;
    QVariantMap m_tool;
    int m_mode = 0;
    Affine2 m_docView; // view saved in the document
    Affine2 m_user;    // view changes on top of it
    QVariantAnimation *m_glide = nullptr; // gliding to a pin: part of the way, 0..1
    Affine2 m_glideUser;                   // m_user as the glide last left it

    Drag m_drag = Drag::None;
    Affine2 m_layerPreview; // while dragging a layer tool
    int m_layerTool = 0;    // the layer drag's tool (4 scale, 5 move, 6 rotate)
    int m_shapeKind = 1;
    QPointF m_shapeAnchor;              // output pixels
    std::vector<float> m_polyPoints;    // x, y, pressure; dragging moves the last
    bool m_shapePending = false; // a rectangle or ellipse still editable (in m_box)
    Affine2 m_shapeView;         // the view it was drawn in
    qint64 m_lastPolyClick = 0;
    QPointF m_lastPolyClickPos;
    QPoint m_pickAt;        // colour picker: output pixel to read (y up)
    bool m_pickPending = false;
    // Selection, output pixels (y up); empty if none.
    QRectF m_selection;
    bool m_moving = false;      // moving it (the editor holds the cut and paste)
    bool m_placing = false;     // ...or an imported image (m_moving is set too)
    int m_modeBeforePlacing = 0;
    int m_cursorStyle = 3;
    int m_smoothing = 0;
    bool m_scaleBrush = false;
    QVariantList m_pressureCurve;
    std::vector<float> m_pressureTable; // empty: the straight line
    double m_brushZoomFrom = 1; // the zoom the pen's sizes are relative to
    double m_cursorSize = -1;   // the brush-size cursor's diameter (device px)
    Box m_box0, m_box, m_boxAtPress;
    Handle m_handle = Handle::Outside;
    QPointF m_handleCorner;     // the dragged corner, as signs (±1, ±1)
    QPointF m_dragStart, m_dragLast;
    Affine2 m_dragStartUser;
    bool m_tabletStroke = false;
    // Touch: the finger acting as the mouse, if any; the two-finger
    // gesture's fingers and its start (centre, spread, angle, view).
    int m_touchId = -1;
    bool m_pinching = false;
    bool m_touchSpent = false; // a gesture happened; wait for all fingers up
    std::array<int, 2> m_pinchIds{-1, -1};
    QPointF m_pinchCentre0;
    double m_pinchSpread0 = 1;
    double m_pinchAngle0 = 0;   // moves on by the threshold once rotating
    bool m_pinchRotating = false;
    Affine2 m_pinchUser0;
    bool m_spaceHeld = false;
    Qt::KeyboardModifiers m_modifiers; // of the latest pointer event
    QPointer<QObject> m_filteredWindow;

    // Playback, if on: the history, the beat shown, and a count bumped
    // whenever either changes (for the renderer).
    std::optional<rust::Box<wy::Playback>> m_playback;
    int m_playbackBeat = 0;
    quint64 m_playbackSerial = 0;
    qreal m_playbackDuration = 30;
    qreal m_playbackTime = 0;
    // While playing: ticks, and the clock the time is taken from (started
    // at m_playFrom seconds).
    QTimer *m_playTimer = nullptr;
    QElapsedTimer m_playClock;
    qreal m_playFrom = 0;
    void playbackTick();
    // Shows the beat for m_playbackTime.
    void showPlaybackTime();
    // The finished drawing's bounds in canvas units (empty if none), and
    // the camera: the view playback is drawn in. The user's view (view())
    // stays as it was, for saving and for when playback ends.
    QRectF m_playbackBounds;
    bool m_playbackFollow = true;
    Affine2 playbackView();
};
