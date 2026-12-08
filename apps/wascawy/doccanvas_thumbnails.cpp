// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: layer thumbnails for the layers panel, rendered on a worker
// thread when layers change.

#include "doccanvas.h"
#include "doccanvas_p.h"
#include "thumbnails.h"

#include <QCoreApplication>
#include <QThreadPool>

#include <memory>
#include <optional>

QString DocCanvas::thumbnailUrl(int layer) const
{
    const auto it = m_thumbRevs.find(layer);
    return QStringLiteral("image://thumb/%1/%2/%3")
        .arg(m_editorGeneration)
        .arg(layer)
        .arg(it == m_thumbRevs.end() ? 0 : it->second);
}

void DocCanvas::updateThumbnails()
{
    if (m_thumbBusy) {
        m_thumbAgain = true; // after the one in progress
        return;
    }
    const rust::Vec<uint64_t> sigs = m_editor->layer_signatures();
    std::vector<uint32_t> changed;
    for (uint32_t layer : m_editor->layer_order())
        if (layer < sigs.size() && (layer >= m_thumbSigs.size() || m_thumbSigs[layer] != sigs[layer]))
            changed.push_back(layer);
    if (changed.empty())
        return;
    m_thumbBusy = true;
    // The signatures these thumbnails will show (others keep theirs).
    auto shown = std::make_shared<std::vector<uint64_t>>(m_thumbSigs);
    shown->resize(sigs.size(), ~0ull);
    for (uint32_t layer : changed)
        (*shown)[layer] = sigs[layer];
    auto job = std::make_shared<std::optional<rust::Box<wy::Thumbnails>>>(
        m_editor->thumbnails(rust::Slice<const uint32_t>(changed.data(), changed.size())));
    const quint64 document = m_editorGeneration;
    QPointer<DocCanvas> self(this);
    // On Qt's global pool, which the application waits for when it quits,
    // so a job still running then can't touch destroyed statics.
    QThreadPool::globalInstance()->start([self, job, shown, document] {
        // 2x the panel's 70 × 50 box, for Retina screens.
        constexpr int w = 140, h = 100;
        rust::Vec<wy::Thumb> thumbs = wy::render_thumbnails(std::move(**job), w, h);
        for (const wy::Thumb &t : thumbs) {
            QImage image(t.rgba.data(), w, h, w * 4, QImage::Format_RGBA8888);
            ThumbnailStore::instance().put(document, t.layer, image.copy());
        }
        std::vector<uint32_t> layers;
        for (const wy::Thumb &t : thumbs)
            layers.push_back(t.layer);
        QCoreApplication *app = QCoreApplication::instance();
        if (!app)
            return;
        QMetaObject::invokeMethod(app, [self, shown, document, layers] {
            if (!self)
                return;
            self->m_thumbBusy = false;
            if (document == self->m_editorGeneration) {
                self->m_thumbSigs = *shown;
                for (uint32_t layer : layers)
                    ++self->m_thumbRevs[int(layer)];
                ++self->m_thumbRevision;
                emit self->thumbnailsChanged();
            }
            if (self->m_thumbAgain || document != self->m_editorGeneration) {
                self->m_thumbAgain = false;
                self->updateThumbnails();
            }
        }, Qt::QueuedConnection);
    });
}
