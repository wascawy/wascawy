// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: the rectangle selection: selecting, moving, scaling and
// turning it, and cut, copy and paste.

#include "doccanvas.h"
#include "doccanvas_p.h"

#include <QQuickWindow>

#include <algorithm>
#include <cmath>

namespace {
QPointF rotated(QPointF p, double angle)
{
    const double c = std::cos(angle), s = std::sin(angle);
    return {c * p.x() - s * p.y(), s * p.x() + c * p.y()};
}
QPointF mapped(const Affine2 &m, QPointF p)
{
    return {m.a * p.x() + m.c * p.y() + m.tx, m.b * p.x() + m.d * p.y() + m.ty};
}
QString nothingSelectedText()
{
    return QCoreApplication::translate("DocCanvas", "Nothing on this layer is in the selection");
}
} // namespace

std::array<QPointF, 4> DocCanvas::boxCorners(const Box &b) const
{
    const double w = b.size.width() / 2, h = b.size.height() / 2;
    std::array<QPointF, 4> out;
    const QPointF signs[4] = {{-1, -1}, {1, -1}, {1, 1}, {-1, 1}};
    for (int i = 0; i < 4; ++i)
        out[i] = b.centre + rotated({signs[i].x() * w, signs[i].y() * h}, b.angle);
    return out;
}

QVariantList DocCanvas::selection() const
{
    if (!m_moving && !m_shapePending && m_selection.isEmpty())
        return {};
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    const Box b = m_moving || m_shapePending ? m_box : Box{m_selection.center(), m_selection.size(), 0};
    const Affine2 toOut = m_shapePending ? shapeToOutput() : Affine2{};
    QVariantList out;
    for (QPointF p : boxCorners(b)) {
        p = mapped(toOut, p);
        out << QPointF(p.x() / dpr, height() - p.y() / dpr);
    }
    return out;
}

bool DocCanvas::canPaste() const
{
    return m_editor->clipboard_width() > 0;
}

void DocCanvas::setSelectionRect(const QRectF &r)
{
    m_selection = r;
    emit selectionChanged();
    update();
}

// What a press at `o` (output pixels) does to the selection: corners scale
// it, just outside them rotates it, inside moves it.
DocCanvas::Handle DocCanvas::handleAt(QPointF o, QPointF *corner) const
{
    if (!m_moving && m_selection.isEmpty())
        return Handle::Outside;
    const Box b = m_moving ? m_box : Box{m_selection.center(), m_selection.size(), 0};
    // Images are placed by moving and scaling only (Mischief can turn them
    // too, but whether it draws their angle isn't known).
    return boxHandleAt(b, o, 1, !m_placing, corner);
}

DocCanvas::Handle DocCanvas::boxHandleAt(const Box &b, QPointF p, double unit, bool canTurn, QPointF *corner) const
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    const QPointF local = rotated(p - b.centre, -b.angle);
    const double w = b.size.width() / 2, h = b.size.height() / 2;
    const double grab = 8 * dpr / unit, turn = 28 * dpr / unit;
    for (QPointF sign : {QPointF(-1, -1), QPointF(1, -1), QPointF(1, 1), QPointF(-1, 1)}) {
        const QPointF d = local - QPointF(sign.x() * w, sign.y() * h);
        const double dist = std::hypot(d.x(), d.y());
        const bool outside = std::abs(local.x()) > w || std::abs(local.y()) > h;
        if (dist <= grab || (outside && dist <= turn && canTurn)) {
            *corner = sign;
            return dist <= grab ? Handle::Scale : Handle::Rotate;
        }
    }
    if (std::abs(local.x()) <= w && std::abs(local.y()) <= h)
        return Handle::Move;
    return Handle::Outside;
}

// Mischief's _UpdateEditing: moves follow the pointer, scaling keeps the
// centre (Shift: the proportions at the press), rotation adds the angle
// swept about the centre.
DocCanvas::Box DocCanvas::draggedBox(const Box &b0, QPointF from, QPointF o) const
{
    Box b = b0;
    switch (m_handle) {
    case Handle::Move:
        b.centre = b0.centre + (o - from);
        break;
    case Handle::Scale: {
        // The dragged corner follows the pointer; the box stays centred.
        const QPointF local = rotated(o - b0.centre, -b0.angle);
        double w = std::max(2 * std::abs(local.x()), 1.0), h = std::max(2 * std::abs(local.y()), 1.0);
        if ((m_modifiers & Qt::ShiftModifier) && b0.size.width() > 0 && b0.size.height() > 0) {
            const double k = std::max(w / b0.size.width(), h / b0.size.height());
            w = b0.size.width() * k;
            h = b0.size.height() * k;
        }
        b.size = QSizeF(w, h);
        break;
    }
    case Handle::Rotate: {
        const QPointF u = from - b0.centre, v = o - b0.centre;
        b.angle = b0.angle + std::atan2(v.y(), v.x()) - std::atan2(u.y(), u.x());
        break;
    }
    case Handle::Outside:
        break;
    }
    return b;
}

void DocCanvas::selectPointer(Phase phase, QPointF pos)
{
    const QPointF o = toOutput(pos);
    if (phase == Phase::Press) {
        QPointF corner;
        const Handle h = handleAt(o, &corner);
        if (h == Handle::Outside && m_placing) { // done placing the image
            finishSelection();
            m_drag = Drag::None;
            return;
        }
        if (h == Handle::Outside) { // a new selection
            finishSelection();
            m_drag = Drag::Select;
            setSelectionRect({});
            return;
        }
        if (!m_moving && !beginSelectionTransform()) {
            m_drag = Drag::None;
            return;
        }
        m_drag = Drag::Selection;
        m_handle = h;
        m_handleCorner = corner;
        m_boxAtPress = m_box;
        return;
    }
    if (m_drag == Drag::Select) {
        const QPointF a = toOutput(m_dragStart);
        double dx = o.x() - a.x(), dy = o.y() - a.y();
        if (m_modifiers & Qt::ShiftModifier) { // square, as Mischief does
            const double m = std::max(std::abs(dx), std::abs(dy));
            dx = std::copysign(m, dx);
            dy = std::copysign(m, dy);
        }
        QRectF r = QRectF(a, QSizeF(dx, dy)).normalized();
        if (phase == Phase::Release && (r.width() < 1 || r.height() < 1))
            r = {};
        setSelectionRect(r);
        return;
    }
    // Moving, scaling or rotating the selection.
    const Box b = draggedBox(m_boxAtPress, toOutput(m_dragStart), o);
    m_box = b;
    // Where it was → where it is: about the original centre, scaled, turned
    // and moved (Mischief's selection transform).
    const double sx = b.size.width() / m_box0.size.width(), sy = b.size.height() / m_box0.size.height();
    const Affine2 xf = Affine2::translate(b.centre.x(), b.centre.y()) * Affine2::rotate(b.angle)
                       * Affine2{sx, 0, 0, sy, 0, 0} * Affine2::translate(-m_box0.centre.x(), -m_box0.centre.y());
    if (m_placing)
        m_editor->place_image(float(b.centre.x()), float(b.centre.y()), float(b.size.width()), float(b.size.height()));
    else
        m_editor->set_selection_transform(toXf(xf), float((sx + sy) / 2));
    emit selectionChanged();
    if (phase == Phase::Release)
        edited();
    update();
}

// Lifts what's in the selection so it can be moved, scaled and rotated.
bool DocCanvas::beginSelectionTransform()
{
    if (!m_editor->begin_selection_transform(toXf(view()), rectOf(m_selection))) {
        flashStatus(activeLayerVisible() ? nothingSelectedText() : hiddenLayerText());
        return false;
    }
    m_moving = true;
    m_box0 = m_box = Box{m_selection.center(), m_selection.size(), 0};
    emit selectionChanged();
    emit documentChanged();
    return true;
}

void DocCanvas::transformSelection()
{
    if (m_moving || m_selection.isEmpty())
        return;
    if (beginSelectionTransform())
        update();
}

void DocCanvas::finishSelection()
{
    finishPendingShape();
    if (m_moving) {
        m_moving = false;
        if (m_placing) {
            m_placing = false;
            m_editor->finish_placing();
            if (m_mode != m_modeBeforePlacing) { // back to the tool before
                m_mode = m_modeBeforePlacing;
                emit modeChanged();
            }
        } else {
            m_editor->end_selection_transform();
        }
        edited();
    }
    if (m_drag == Drag::Selection || m_drag == Drag::Select)
        m_drag = Drag::None;
    m_selection = {};
    emit selectionChanged();
}

void DocCanvas::cutSelection()
{
    if (m_moving) {
        flashStatus(tr("Finish moving the selection first"));
        return;
    }
    if (m_selection.isEmpty())
        return;
    if (!m_editor->cut_selection(toXf(view()), rectOf(m_selection))) {
        flashStatus(activeLayerVisible() ? nothingSelectedText() : hiddenLayerText());
        return;
    }
    finishSelection();
    edited();
}

void DocCanvas::copySelection()
{
    if (m_moving) {
        flashStatus(tr("Finish moving the selection first"));
        return;
    }
    if (m_selection.isEmpty())
        return;
    if (!m_editor->copy_selection(toXf(view()), rectOf(m_selection))) {
        flashStatus(activeLayerVisible() ? nothingSelectedText() : hiddenLayerText());
        return;
    }
    finishSelection();
}

void DocCanvas::pasteSelection()
{
    finishSelection();
    const float w = m_editor->clipboard_width(), h = m_editor->clipboard_height();
    if (w <= 0) {
        flashStatus(tr("Nothing to paste"));
        return;
    }
    // Centred in the window, like Mischief, on a new layer, with the
    // layer move tool to place it.
    const QPointF size = toOutput(QPointF(width(), 0));
    if (m_editor->paste(toXf(view()), float((size.x() - w) / 2), float((size.y() - h) / 2))) {
        edited();
        setMode(5);
    }
}

void DocCanvas::deselect()
{
    finishSelection();
}
