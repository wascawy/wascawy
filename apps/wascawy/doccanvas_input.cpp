// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: input: pointer, tablet, mouse, touch, wheel and keys, drawing
// strokes and shapes, and picking colours.

#include "doccanvas.h"
#include "doccanvas_p.h"
#include "macpen.h"

#include <QNativeGestureEvent>
#include <QQuickWindow>
#include <QTabletEvent>
#include <QDateTime>
#include <QLineF>
#include <QtMath>

#include <algorithm>
#include <array>
#include <cmath>

void DocCanvas::pointer(Phase phase, QPointF pos, qreal pressure, bool navigate)
{
    // Playback's camera is its own: presses leave the view alone.
    if (m_playback && m_drag == Drag::None)
        return;
    const float p = float(std::clamp(pressure, 0.0, 1.0));
    if (phase == Phase::Press) {
        stopGlide();
        emit pressed();
        m_dragStart = m_dragLast = pos;
        m_dragStartUser = m_user;
        m_layerTool = m_mode;
        // Space + drag: Mischief's continuous transforms
        // (_appProcessStartXformShortcut): pan, with Cmd/Ctrl zoom, with
        // Shift rotate; the active layer instead of the view when a layer
        // tool is chosen.
        const bool layerTool = m_mode >= 4 && m_mode <= 6;
        Drag space = Drag::Pan;
        if (m_spaceHeld) {
            const Qt::KeyboardModifiers mods = m_modifiers; // of this press
            const int kind = mods & Qt::ControlModifier ? 1 : mods & Qt::ShiftModifier ? 3 : 2; // zoom, rotate, pan
            space = kind == 1 ? Drag::Zoom : kind == 3 ? Drag::Rotate : Drag::Pan;
            if (layerTool) {
                space = Drag::Layer;
                m_layerTool = kind == 1 ? 4 : kind == 3 ? 6 : 5;
            }
        }
        m_drag = navigate                ? Drag::Pan
                 : m_spaceHeld           ? space
                 : m_mode == 1           ? Drag::Zoom
                 : m_mode == 2           ? Drag::Pan
                 : m_mode == 3           ? Drag::Rotate
                 : m_mode == 7           ? Drag::Pick
                 : m_mode == 8           ? Drag::Shape
                 : m_mode == 9           ? Drag::Select
                 : m_mode >= 4           ? Drag::Layer
                                         : Drag::Draw;
        if (m_drag == Drag::Pick) {
            pick(pos);
            return;
        }
        if (m_drag == Drag::Shape) {
            shapePointer(phase, pos, p);
            return;
        }
        if (m_drag == Drag::Select) {
            selectPointer(phase, pos);
            return;
        }
        if (m_drag == Drag::Layer) {
            if (!activeLayerVisible()) { // Mischief refuses too
                flashStatus(hiddenLayerText());
                m_drag = Drag::None;
                return;
            }
            m_layerPreview = {};
        }
        if (m_drag == Drag::Draw) {
            const QPointF o = toOutput(pos);
            m_editor->begin_stroke(toXf(view()), float(o.x()), float(o.y()), p);
            update();
        }
        return;
    }
    switch (m_drag) {
    case Drag::None:
        return;
    case Drag::Draw: {
        const QPointF o = toOutput(pos);
        m_editor->add_sample(float(o.x()), float(o.y()), p);
        if (phase == Phase::Release) {
            m_editor->end_stroke();
            edited();
        }
        update();
        break;
    }
    case Drag::Pan:
        panBy(pos - m_dragLast);
        break;
    case Drag::Zoom: {
        // Drag up to zoom in around where the drag started.
        const QPointF c = toOutput(m_dragStart);
        const double k = std::pow(1.01, m_dragStart.y() - pos.y());
        m_user = Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-c.x(), -c.y())
                 * m_dragStartUser;
        limitZoom(c);
        emit viewChanged();
        update();
        break;
    }
    case Drag::Pick:
        pick(pos);
        break;
    case Drag::Shape:
        shapePointer(phase, pos, p);
        break;
    case Drag::Select:
    case Drag::Selection:
        selectPointer(phase, pos);
        break;
    case Drag::Layer: {
        double zoomScale = 1;
        m_layerPreview = layerDrag(pos, &zoomScale);
        if (phase == Phase::Release) {
            m_drag = Drag::None; // the preview ends as the transform lands
            transformLayer(m_layerPreview, zoomScale);
            m_layerPreview = {};
        }
        update();
        break;
    }
    case Drag::Rotate: {
        // Rotate around the canvas centre by the angle swept by the pointer.
        const QPointF c = outputCentre(), a = toOutput(m_dragStart) - c, b = toOutput(pos) - c;
        const double angle = std::atan2(b.y(), b.x()) - std::atan2(a.y(), a.x());
        m_user = Affine2::translate(c.x(), c.y()) * Affine2::rotate(angle) * Affine2::translate(-c.x(), -c.y())
                 * m_dragStartUser;
        update();
        break;
    }
    }
    m_dragLast = pos;
    if (phase == Phase::Release)
        m_drag = Drag::None;
}

void DocCanvas::setShapeKind(int kind)
{
    if (kind == m_shapeKind)
        return;
    finishPolyline(true);
    finishPendingShape();
    m_shapeKind = kind;
    emit shapeKindChanged();
}

// The shape from the press to `to` (or the polyline so far), in the
// bridge's terms: rectangles corner to corner, ellipses from the centre,
// both square with Shift (Mischief's rules).
std::pair<uint8_t, std::vector<float>> DocCanvas::shapeNow(QPointF to, float pressure) const
{
    const QPointF o = toOutput(to), a = m_shapeAnchor;
    double dx = a.x() - o.x(), dy = a.y() - o.y();
    if (m_modifiers & Qt::ShiftModifier) {
        const double m = std::max(std::abs(dx), std::abs(dy));
        dx = std::copysign(m, dx);
        dy = std::copysign(m, dy);
    }
    switch (m_shapeKind) {
    case 0:
        return {0, {float(a.x()), float(a.y()), pressure, float(o.x()), float(o.y()), pressure}};
    case 1:
        return {3, {float(a.x() - dx / 2), float(a.y() - dy / 2), float(std::abs(dx)), float(std::abs(dy))}};
    case 2:
        return {4, {float(a.x()), float(a.y()), float(2 * std::abs(dx)), float(2 * std::abs(dy))}};
    default:
        return {uint8_t(m_shapeKind == 4 ? 2 : 1), m_polyPoints};
    }
}

void DocCanvas::shapePointer(Phase phase, QPointF pos, float pressure)
{
    const QPointF o = toOutput(pos);
    const bool poly = m_shapeKind >= 3;
    if (m_shapePending) {
        // Editing the rectangle or ellipse just drawn (in its own view's
        // pixels, so it stays put if the view has changed since).
        const Affine2 fromOut = shapeToOutput().inverse();
        const QPointF p = QPointF(fromOut.a * o.x() + fromOut.c * o.y() + fromOut.tx,
                                  fromOut.b * o.x() + fromOut.d * o.y() + fromOut.ty);
        if (phase == Phase::Press) {
            QPointF corner;
            m_handle = boxHandleAt(m_box, p, shapeToOutput().uniformScale(), true, &corner);
            if (m_handle == Handle::Outside) { // committed; this press draws nothing
                finishPendingShape();
                m_drag = Drag::None;
                return;
            }
            m_handleCorner = corner;
            m_boxAtPress = m_box;
            m_shapeAnchor = p; // where the edit started
            return;
        }
        if (m_handle == Handle::Outside)
            return;
        m_box = draggedBox(m_boxAtPress, m_shapeAnchor, p);
        if (phase == Phase::Release)
            m_handle = Handle::Outside;
        showPendingShape();
        return;
    }
    if (phase == Phase::Press) {
        if (poly) {
            const qint64 now = QDateTime::currentMSecsSinceEpoch();
            const QPointF d = o - m_lastPolyClickPos;
            const bool doubleClick = !m_polyPoints.empty() && now - m_lastPolyClick < 400 && QPointF::dotProduct(d, d) < 100;
            m_lastPolyClick = now;
            m_lastPolyClickPos = o;
            if (doubleClick) {
                m_drag = Drag::None;
                finishPolyline(true);
                return;
            }
            // Each press adds a point; dragging moves it until release.
            m_polyPoints.insert(m_polyPoints.end(), {float(o.x()), float(o.y()), pressure});
        } else {
            m_shapeAnchor = o;
        }
    } else if (poly && m_polyPoints.size() >= 3) {
        const size_t n = m_polyPoints.size();
        m_polyPoints[n - 3] = float(o.x());
        m_polyPoints[n - 2] = float(o.y());
        m_polyPoints[n - 1] = pressure;
    }
    const auto [kind, values] = shapeNow(pos, pressure);
    const rust::Slice<const float> v(values.data(), values.size());
    if (phase == Phase::Release && !poly) {
        const QPointF d = o - m_shapeAnchor;
        if (QPointF::dotProduct(d, d) < 1) {
            m_editor->clear_live_shape();
        } else if (kind == 3 || kind == 4) { // stays editable until committed
            m_shapePending = true;
            m_shapeView = view();
            m_box = Box{{values[0], values[1]}, {values[2], values[3]}, 0};
            m_handle = Handle::Outside;
            showPendingShape();
            return;
        } else {
            m_editor->add_shape(toXf(view()), kind, v);
            edited();
        }
    } else {
        m_editor->set_live_shape(toXf(view()), kind, v);
    }
    update();
}

Affine2 DocCanvas::shapeToOutput() const
{
    return view() * m_shapeView.inverse();
}

namespace {
// The bridge's values for an editable shape's box: centre, size, and the
// angle in degrees (counter-clockwise), as Mischief stores it.
std::array<float, 5> boxValues(QPointF centre, QSizeF size, double angle)
{
    return {float(centre.x()), float(centre.y()), float(size.width()), float(size.height()),
            float(qRadiansToDegrees(angle))};
}
} // namespace

void DocCanvas::showPendingShape()
{
    const auto v = boxValues(m_box.centre, m_box.size, m_box.angle);
    m_editor->set_live_shape(toXf(m_shapeView), m_shapeKind == 2 ? 4 : 3, rust::Slice<const float>(v.data(), v.size()));
    emit selectionChanged();
    update();
}

// Mischief's FinalizeDrawing for a rectangle or ellipse still editable: it
// goes into the document as it now is (one undo step).
void DocCanvas::finishPendingShape()
{
    if (!m_shapePending)
        return;
    m_shapePending = false;
    m_handle = Handle::Outside;
    if (m_drag == Drag::Shape)
        m_drag = Drag::None;
    const auto v = boxValues(m_box.centre, m_box.size, m_box.angle);
    m_editor->add_shape(toXf(m_shapeView), m_shapeKind == 2 ? 4 : 3, rust::Slice<const float>(v.data(), v.size()));
    emit selectionChanged();
    edited();
}

// Ends a polyline or polygon: adds it (if it has two points) or drops it.
void DocCanvas::finishPolyline(bool keep)
{
    if (m_polyPoints.empty())
        return;
    // Drop the point following the pen if it repeats the last click.
    std::vector<float> &p = m_polyPoints;
    while (p.size() >= 6 && p[p.size() - 3] == p[p.size() - 6] && p[p.size() - 2] == p[p.size() - 5])
        p.resize(p.size() - 3);
    if (keep && p.size() >= 6) {
        m_editor->add_shape(toXf(view()), uint8_t(m_shapeKind == 4 ? 2 : 1), rust::Slice<const float>(p.data(), p.size()));
        edited();
    } else {
        m_editor->clear_live_shape();
    }
    p.clear();
    update();
}

// Reads the colour under `pos` from the next frame (see colorPicked).
void DocCanvas::pick(QPointF pos)
{
    const QPointF o = toOutput(pos);
    m_pickAt = QPoint(int(std::floor(o.x())), int(std::floor(o.y())));
    m_pickPending = true;
    update();
}

bool DocCanvas::eventFilter(QObject *watched, QEvent *e)
{
    switch (e->type()) {
    case QEvent::TabletPress:
    case QEvent::TabletMove:
    case QEvent::TabletRelease:
        if (handleWindowTablet(static_cast<QTabletEvent *>(e)))
            return true;
        break;
    default:
        break;
    }
    return QQuickRhiItem::eventFilter(watched, e);
}

bool DocCanvas::handleWindowTablet(QTabletEvent *e)
{
    const QPointF local = mapFromScene(e->position());
    m_modifiers = e->modifiers();
    if (e->type() == QEvent::TabletPress) {
        // Leave presses on panels (items marked `blocksPen`) to them.
        if (!contains(local))
            return false;
        // Leave them to an open popup (a menu or dialog) too: they live in
        // Qt Quick Controls' overlay, a child of the window's root item. A
        // press outside a menu then just closes it. Tooltips are in the
        // overlay too but don't count: on touch screens a button's tooltip
        // can stay up after a tap, and the pen's next press would go to it
        // (and on to the canvas as a mouse press, without pressure).
        if (QQuickWindow *w = window()) {
            for (QQuickItem *overlay : w->contentItem()->childItems()) {
                if (!overlay->isVisible() || !overlay->inherits("QQuickOverlay"))
                    continue;
                for (QQuickItem *item : overlay->childItems()) {
                    // A popup's item has the popup as its QObject parent.
                    if (item->isVisible() && !(item->parent() && item->parent()->inherits("QQuickToolTip")))
                        return false;
                }
            }
        }
        for (QQuickItem *item = window() ? window()->contentItem() : nullptr; item;) {
            if (item != this && item->property("blocksPen").toBool())
                return false;
            const QPointF p = item->mapFromScene(e->position());
            item = item->childAt(p.x(), p.y());
        }
        m_tabletStroke = true;
        pointer(Phase::Press, local, penPressure(e->pressure()));
    } else if (!m_tabletStroke) {
        return false;
    } else if (e->type() == QEvent::TabletRelease) {
        m_tabletStroke = false;
        pointer(Phase::Release, local, penPressure(e->pressure()));
    } else {
        pointer(Phase::Move, local, penPressure(e->pressure()));
    }
    e->accept();
    return true;
}

bool DocCanvas::event(QEvent *e)
{
    if (e->type() == QEvent::NativeGesture) {
        auto *g = static_cast<QNativeGestureEvent *>(e);
        if (g->gestureType() == Qt::ZoomNativeGesture) {
            if (!m_playback)
                zoomAt(g->position(), 1.0 + g->value());
            return true;
        }
    }
    return QQuickRhiItem::event(e);
}

void DocCanvas::wheelEvent(QWheelEvent *e)
{
    if (m_playback) {
        e->accept();
        return;
    }
    if (e->modifiers() & (Qt::ControlModifier | Qt::MetaModifier)) {
        zoomAt(e->position(), std::pow(1.0015, e->angleDelta().y()));
    } else {
        // Trackpads give pixel deltas; mouse wheels only angle deltas.
        panBy(e->pixelDelta().isNull() ? QPointF(e->angleDelta()) / 2.0 : QPointF(e->pixelDelta()));
    }
    e->accept();
}

qreal DocCanvas::penPressure(qreal raw) const
{
    return wy::map_pressure(rust::Slice<const float>(m_pressureTable.data(), m_pressureTable.size()), float(raw));
}

// Pen input that arrives as mouse events: real pressure from macOS,
// through the pressure curve. macOS matches mouse and trackpad events too
// (their pressure is passed on as before, but not through the curve).
qreal DocCanvas::mousePressure(const QMouseEvent *e) const
{
    MacPenSample native;
    if (!macPenLookup(e->timestamp(), &native))
        return 1.0;
    return native.tablet ? penPressure(native.pressure) : native.pressure;
}

void DocCanvas::mousePressEvent(QMouseEvent *e)
{
    m_modifiers = e->modifiers();
    forceActiveFocus();
    pointer(Phase::Press, e->position(), mousePressure(e), e->button() == Qt::MiddleButton);
    e->accept();
}

void DocCanvas::mouseMoveEvent(QMouseEvent *e)
{
    m_modifiers = e->modifiers();
    pointer(Phase::Move, e->position(), mousePressure(e));
}

void DocCanvas::mouseReleaseEvent(QMouseEvent *e)
{
    m_modifiers = e->modifiers();
    pointer(Phase::Release, e->position(), mousePressure(e));
}

// The mouse taken away mid-drag (a handler or popup grabbed it): no
// release will come, so drop what the press started, as touchUngrabEvent
// does. Qt calls this after an ordinary release too, when m_drag is None.
void DocCanvas::mouseUngrabEvent()
{
    if (m_drag != Drag::None && !m_tabletStroke && m_touchId < 0)
        abandonDrag();
}

// One finger is the mouse (pressure 1). A second finger drops what the
// first started and the two pan, zoom and rotate: the canvas point under
// their centre stays under it, scaled by how far they've spread and, once
// they've turned past kTouchRotateThreshold, turned with them. Lifting one
// ends the gesture; nothing more happens until all are up. Touches during
// a pen stroke (a resting palm) are taken and ignored.
namespace {
// How far two fingers turn before the view rotates with them (radians).
constexpr double kTouchRotateThreshold = qDegreesToRadians(8.0);
} // namespace

void DocCanvas::touchEvent(QTouchEvent *e)
{
    e->accept();
    if (m_playback)
        return;
    if (m_tabletStroke && m_touchId < 0 && !m_pinching)
        return;
    QList<const QEventPoint *> down;
    if (e->type() != QEvent::TouchEnd)
        for (const QEventPoint &p : e->points())
            if (p.state() != QEventPoint::Released)
                down.append(&p);

    if (down.size() >= 2) {
        if (m_touchId >= 0) {
            abandonDrag();
            m_touchId = -1;
        }
        const QPointF a = down[0]->position(), b = down[1]->position();
        const std::array<int, 2> ids{down[0]->id(), down[1]->id()};
        const double spread = std::max(QLineF(a, b).length(), 1.0);
        const QPointF d = toOutput(b) - toOutput(a); // y up, as the view's angles
        const double angle = std::atan2(d.y(), d.x());
        if (!m_pinching || ids != m_pinchIds) { // (re)start from here
            m_pinching = m_touchSpent = true;
            m_pinchIds = ids;
            m_pinchCentre0 = (a + b) / 2;
            m_pinchSpread0 = spread;
            m_pinchAngle0 = angle;
            m_pinchRotating = false;
            stopGlide();
            m_pinchUser0 = m_user;
            return;
        }
        // Rotation waits until the fingers have turned past a threshold, so
        // pinches and pans stay level, then follows from there (no jump).
        double turn = std::remainder(angle - m_pinchAngle0, 2 * M_PI);
        if (!m_pinchRotating && std::abs(turn) >= kTouchRotateThreshold) {
            m_pinchRotating = true;
            m_pinchAngle0 += std::copysign(kTouchRotateThreshold, turn);
            turn = std::remainder(angle - m_pinchAngle0, 2 * M_PI);
        }
        const QPointF c = toOutput((a + b) / 2), c0 = toOutput(m_pinchCentre0);
        m_user = Affine2::translate(c.x(), c.y()) * Affine2::rotate(m_pinchRotating ? turn : 0.0)
                 * Affine2::scale(spread / m_pinchSpread0) * Affine2::translate(-c0.x(), -c0.y()) * m_pinchUser0;
        limitZoom(c);
        emit viewChanged();
        update();
        return;
    }
    m_pinching = false;
    if (down.isEmpty() && m_touchSpent) {
        resetTouch();
        return;
    }
    if (m_touchSpent)
        return;
    for (const QEventPoint &p : e->points()) {
        m_modifiers = e->modifiers();
        if (m_touchId < 0 && p.state() == QEventPoint::Pressed) {
            m_touchId = p.id();
            forceActiveFocus();
            pointer(Phase::Press, p.position(), 1.0);
        } else if (p.id() == m_touchId) {
            const bool up = p.state() == QEventPoint::Released || e->type() == QEvent::TouchEnd;
            pointer(up ? Phase::Release : Phase::Move, p.position(), 1.0);
            if (up)
                m_touchId = -1;
        }
    }
}

// Touches taken away (the system claimed them, a popup opened).
void DocCanvas::touchUngrabEvent()
{
    if (m_touchId >= 0)
        abandonDrag();
    resetTouch();
}

void DocCanvas::resetTouch()
{
    m_touchId = -1;
    m_pinching = m_touchSpent = false;
    m_pinchIds = {-1, -1};
}

void DocCanvas::abandonDrag()
{
    switch (m_drag) {
    case Drag::Draw:
        m_editor->cancel_stroke();
        break;
    case Drag::Shape:
        if (m_shapePending) { // keeps what the edit got to
            m_handle = Handle::Outside;
            break;
        }
        if (m_shapeKind >= 3 && m_polyPoints.size() >= 3) // the point this press added
            m_polyPoints.resize(m_polyPoints.size() - 3);
        if (m_shapeKind >= 3 && !m_polyPoints.empty()) {
            const auto [kind, values] = shapeNow(m_dragLast, 1);
            m_editor->set_live_shape(toXf(view()), kind, rust::Slice<const float>(values.data(), values.size()));
        } else {
            m_editor->clear_live_shape();
        }
        break;
    case Drag::Layer:
        m_layerPreview = {};
        break;
    case Drag::Select:
    case Drag::Selection:
        selectPointer(Phase::Release, m_dragLast); // keeps what the drag got to
        break;
    default:
        break;
    }
    m_drag = Drag::None;
    update();
}

void DocCanvas::keyPressEvent(QKeyEvent *e)
{
    if (e->key() == Qt::Key_Space && !e->isAutoRepeat()) {
        m_spaceHeld = true;
        return;
    }
    if (m_mode == 9 && (m_moving || !m_selection.isEmpty())
        && (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter || e->key() == Qt::Key_Escape)) {
        finishSelection();
        return;
    }
    // Mischief's Escape commits an editable shape, as Return does.
    if (m_mode == 8 && m_shapePending
        && (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter || e->key() == Qt::Key_Escape)) {
        finishPendingShape();
        return;
    }
    if (m_mode == 8 && !m_polyPoints.empty()) {
        if (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter) {
            finishPolyline(true);
            return;
        }
        if (e->key() == Qt::Key_Escape) {
            finishPolyline(false);
            return;
        }
    }
    // Arrow keys nudge the layer with the move tool, like Mischief: one
    // pixel on screen (ten with Shift), each its own undo step.
    if (m_mode == 5 && m_drag == Drag::None) {
        const double step = e->modifiers() & Qt::ShiftModifier ? 10 : 1;
        const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
        double dx = 0, dy = 0;
        switch (e->key()) {
        case Qt::Key_Left: dx = -step; break;
        case Qt::Key_Right: dx = step; break;
        case Qt::Key_Up: dy = step; break; // output y is up
        case Qt::Key_Down: dy = -step; break;
        default: break;
        }
        if (dx != 0 || dy != 0) {
            transformLayer(Affine2::translate(dx * dpr, dy * dpr), 1);
            return;
        }
    }
    QQuickRhiItem::keyPressEvent(e);
}

void DocCanvas::keyReleaseEvent(QKeyEvent *e)
{
    if (e->key() == Qt::Key_Space && !e->isAutoRepeat()) {
        m_spaceHeld = false;
        return;
    }
    QQuickRhiItem::keyReleaseEvent(e);
}
