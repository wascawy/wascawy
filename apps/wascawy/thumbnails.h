// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// image://thumb/<document>/<layer>/<revision>
// Layer thumbnails for the layers panel. DocCanvas renders them on a
// worker thread (see DocCanvas::updateThumbnails) and stores them here;
// the revision in the URL only makes QML reload.

#include <QImage>
#include <QMutex>
#include <QQuickImageProvider>

#include <map>
#include <utility>

class ThumbnailStore
{
public:
    static ThumbnailStore &instance();
    void put(quint64 document, quint32 layer, QImage image);
    QImage get(quint64 document, quint32 layer) const;
    // Drops thumbnails of other documents.
    void keepOnly(quint64 document);

private:
    mutable QMutex m_mutex;
    std::map<std::pair<quint64, quint32>, QImage> m_images;
};

class ThumbnailProvider : public QQuickImageProvider
{
public:
    ThumbnailProvider() : QQuickImageProvider(QQuickImageProvider::Image) {}
    QImage requestImage(const QString &id, QSize *size, const QSize &requested) override;
};
