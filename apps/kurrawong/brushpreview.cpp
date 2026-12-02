#include "brushpreview.h"

#include "rust/cxx.h"
#include "kw_bridge/lib.h"

QImage BrushPreviewProvider::requestImage(const QString &id, QSize *size, const QSize &requested)
{
    const QStringList f = id.split(QLatin1Char(','));
    auto num = [&](int i, double fallback) {
        bool ok = false;
        const double v = f.value(i).toDouble(&ok);
        return ok ? v : fallback;
    };
    const int w = requested.width() > 0 ? requested.width() : 240;
    const int h = requested.height() > 0 ? requested.height() : 80;
    kw::ToolSettings t{};
    t.kind = uint32_t(num(0, 0));
    t.r = uint8_t(num(1, 0));
    t.g = uint8_t(num(2, 0));
    t.b = uint8_t(num(3, 0));
    t.size = float(num(4, 20));
    t.size_min = float(num(5, 1));
    t.opacity = float(num(6, 1));
    t.opacity_min = float(num(7, 0));
    t.noise = float(num(8, 0));
    t.eraser = false;
    const rust::Vec<uint8_t> px = kw::brush_preview(t, uint32_t(w), uint32_t(h), uint8_t(num(9, 255)),
                                                    uint8_t(num(10, 255)), uint8_t(num(11, 255)));
    QImage img(px.data(), w, h, QImage::Format_RGBA8888);
    if (size)
        *size = img.size();
    return img.copy();
}
