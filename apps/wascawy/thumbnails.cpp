// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "thumbnails.h"

#include <QMutexLocker>
#include <QStringList>

ThumbnailStore &ThumbnailStore::instance()
{
    static ThumbnailStore store;
    return store;
}

void ThumbnailStore::put(quint64 document, quint32 layer, QImage image)
{
    QMutexLocker lock(&m_mutex);
    m_images[{document, layer}] = std::move(image);
}

QImage ThumbnailStore::get(quint64 document, quint32 layer) const
{
    QMutexLocker lock(&m_mutex);
    const auto it = m_images.find({document, layer});
    return it == m_images.end() ? QImage() : it->second;
}

void ThumbnailStore::keepOnly(quint64 document)
{
    QMutexLocker lock(&m_mutex);
    for (auto it = m_images.begin(); it != m_images.end();)
        it = it->first.first == document ? std::next(it) : m_images.erase(it);
}

QImage ThumbnailProvider::requestImage(const QString &id, QSize *size, const QSize &)
{
    const QStringList parts = id.split(QLatin1Char('/'));
    QImage image = ThumbnailStore::instance().get(parts.value(0).toULongLong(), parts.value(1).toUInt());
    if (image.isNull()) { // not rendered yet: blank
        image = QImage(2, 2, QImage::Format_RGBA8888);
        image.fill(Qt::white);
    }
    if (size)
        *size = image.size();
    return image;
}
