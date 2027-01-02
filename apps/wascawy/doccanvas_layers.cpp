// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: layer commands for the layers panel and menus, pins, and the
// layer transform tools.

#include "doccanvas.h"
#include "doccanvas_p.h"

#include <algorithm>
#include <cmath>

QVariantList DocCanvas::layers() const
{
    const rust::Vec<wy::LayerInfo> infos = m_editor->layer_infos();
    const rust::Vec<uint32_t> order = m_editor->layer_order();
    QVariantList out;
    for (size_t k = order.size(); k-- > 0;) {
        const uint32_t *it = &order[k];
        if (*it >= infos.size())
            continue;
        const wy::LayerInfo &l = infos[*it];
        out << QVariantMap{{QStringLiteral("index"), int(l.index)},
                           {QStringLiteral("name"), str(l.name)},
                           {QStringLiteral("visible"), l.visible},
                           {QStringLiteral("opacity"), l.opacity}};
    }
    return out;
}

int DocCanvas::activeLayer() const { return int(m_editor->active_layer()); }

bool DocCanvas::activeLayerVisible() const
{
    const auto infos = m_editor->layer_infos();
    const uint32_t active = m_editor->active_layer();
    return std::any_of(infos.begin(), infos.end(), [&](const wy::LayerInfo &l) { return l.index == active && l.visible; });
}

void DocCanvas::setActiveLayer(int layer)
{
    if (layer < 0 || layer == activeLayer())
        return;
    finishPendingShape(); // it belongs to the active layer
    m_editor->set_active_layer(uint32_t(layer));
    emit documentChanged();
}

void DocCanvas::addLayer()
{
    finishPendingShape(); // it belongs to the active layer
    m_editor->add_layer();
    edited();
}

void DocCanvas::setLayerVisible(int layer, bool visible)
{
    m_editor->set_layer_visible(uint32_t(layer), visible);
    edited();
}

void DocCanvas::setLayerOpacity(int layer, qreal opacity)
{
    m_editor->set_layer_opacity(uint32_t(layer), float(opacity));
    edited();
}

void DocCanvas::renameLayer(int layer, const QString &name)
{
    m_editor->set_layer_name(uint32_t(layer), name.toStdString());
    edited();
}

void DocCanvas::moveActiveLayer(bool up)
{
    finishPendingShape(); // it belongs to the active layer
    if (m_editor->move_layer(m_editor->active_layer(), up))
        edited();
}

void DocCanvas::deleteActiveLayer()
{
    finishPendingShape(); // it belongs to the active layer
    if (m_editor->delete_active_layer())
        edited();
}

void DocCanvas::clearActiveLayer()
{
    finishPendingShape(); // it belongs to the active layer
    if (m_editor->clear_active_layer())
        edited();
    else
        flashStatus(hiddenLayerText());
}

void DocCanvas::clearCanvas()
{
    finishSelection();
    if (m_editor->clear_canvas())
        edited();
}

void DocCanvas::flipLayer(bool horizontally)
{
    finishSelection();
    transformLayer(aboutCentre(horizontally ? Affine2{-1, 0, 0, 1, 0, 0} : Affine2{1, 0, 0, -1, 0, 0}), 1.0);
}

void DocCanvas::mergeActiveLayerDown()
{
    finishPendingShape(); // it belongs to the active layer
    if (m_editor->merge_active_layer_down())
        edited();
    else
        flashStatus(hiddenLayerText());
}

QVariantList DocCanvas::pins() const
{
    QVariantList out;
    for (const wy::PinInfo &p : m_editor->pins())
        out << QVariantMap{{QStringLiteral("name"), str(p.name)}};
    return out;
}

// A pin stores the view relative to the window centre (inferred: Mischief's
// "Home" pin is the identity view offset by half its window size). Mischief
// jumps there; this glides.
void DocCanvas::goToPin(int index)
{
    const rust::Vec<wy::PinInfo> pins = m_editor->pins();
    if (index < 0 || size_t(index) >= pins.size())
        return;
    const QPointF c = outputCentre();
    glideTo(Affine2::translate(c.x(), c.y()) * Affine2::from(pins[size_t(index)].matrix));
}

void DocCanvas::addPin()
{
    const QPointF c = outputCentre();
    // English, as Mischief names them: the name is saved in the file.
    const QString name = QStringLiteral("Pin %1").arg(m_editor->pins().size() + 1);
    if (m_editor->add_pin(name.toStdString(), toXf(Affine2::translate(-c.x(), -c.y()) * view())))
        edited();
    else
        setStatus(tr("This file's format (Mischief 2.0) can't store pins"));
}

void DocCanvas::removePin(int index)
{
    m_editor->remove_pin(size_t(std::max(index, 0)));
    edited();
}

// Like the view tools, but for the active layer and pivoting on the centre
// of the window, as Mischief's layer tools do: drag up to scale, drag to
// move, sweep around the centre to rotate.
Affine2 DocCanvas::layerDrag(QPointF pos, double *zoomScale) const
{
    const QPointF c = outputCentre(), a = toOutput(m_dragStart), b = toOutput(pos);
    switch (m_layerTool) {
    case 4: {
        const double k = std::pow(1.01, m_dragStart.y() - pos.y());
        *zoomScale = k;
        return Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-c.x(), -c.y());
    }
    case 5:
        return Affine2::translate(b.x() - a.x(), b.y() - a.y());
    default: {
        const QPointF u = a - c, v = b - c;
        const double angle = std::atan2(v.y(), v.x()) - std::atan2(u.y(), u.x());
        return Affine2::translate(c.x(), c.y()) * Affine2::rotate(angle) * Affine2::translate(-c.x(), -c.y());
    }
    }
}

void DocCanvas::transformLayer(const Affine2 &xf, double zoomScale)
{
    if (xf == Affine2{})
        return; // a click without a drag
    if (m_editor->transform_active_layer(toXf(view()), toXf(xf), float(zoomScale)))
        edited();
    else
        flashStatus(hiddenLayerText());
}
