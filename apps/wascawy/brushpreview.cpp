// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "brushpreview.h"

#include <algorithm>

#include "rust/cxx.h"
#include "wy_bridge/lib.h"

QImage BrushPreviewProvider::requestImage(const QString &id, QSize *size, const QSize &requested)
{
    const QStringList f = id.split(QLatin1Char(','));
    auto num = [&](int i, double fallback) {
        bool ok = false;
        const double v = f.value(i).toDouble(&ok);
        return ok ? v : fallback;
    };
    // Same limits as the engine side, so the buffer matches the QImage.
    const int w = std::clamp(requested.width() > 0 ? requested.width() : 240, 1, 2048);
    const int h = std::clamp(requested.height() > 0 ? requested.height() : 80, 1, 2048);
    wy::ToolSettings t{};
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
    const rust::Vec<uint8_t> px = wy::brush_preview(t, uint32_t(w), uint32_t(h), uint8_t(num(9, 255)),
                                                    uint8_t(num(10, 255)), uint8_t(num(11, 255)));
    QImage img(px.data(), w, h, QImage::Format_RGBA8888);
    if (size)
        *size = img.size();
    return img.copy();
}
