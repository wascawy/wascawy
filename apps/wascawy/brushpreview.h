// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// image://brush/<kind>,<r>,<g>,<b>,<size>,<sizeMin>,<opacity>,<opacityMin>,<noise>,<paperR>,<paperG>,<paperB>
// A sample stroke drawn by the engine's reference renderer, for the brush
// panel's buttons. Rendered off the GUI thread.

#include <QQuickImageProvider>

class BrushPreviewProvider : public QQuickImageProvider
{
public:
    BrushPreviewProvider()
        : QQuickImageProvider(QQuickImageProvider::Image, QQuickImageProvider::ForceAsynchronousImageLoading)
    {
    }

    QImage requestImage(const QString &id, QSize *size, const QSize &requested) override;
};
