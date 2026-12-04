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
