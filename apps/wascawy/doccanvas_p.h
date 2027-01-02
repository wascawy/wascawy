// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// Helpers shared by the doccanvas*.cpp files (DocCanvas's implementation is
// split by area across them).

#include "scenerenderer.h"

#include <QCoreApplication>
#include <QRectF>
#include <QString>
#include <QUrl>

// Mischief's zoom range (it warns outside it when fitting a view). Strokes
// are stored through f32 pen transforms, so far beyond it they'd jitter.
inline constexpr double kMinZoom = 1e-9, kMaxZoom = 50000;

inline wy::Xf toXf(const Affine2 &a)
{
    return {a.a, a.b, a.c, a.d, a.tx, a.ty};
}

inline QString str(const rust::String &s)
{
    return QString::fromUtf8(s.data(), qsizetype(s.size()));
}

// Files are read and written with QFile, not in Rust: on Android the file
// dialogs return content:// URIs, which only Qt can open.
inline QString localPath(const QUrl &url)
{
    return url.isLocalFile() ? url.toLocalFile() : url.toString();
}

inline wy::Rgba rectOf(const QRectF &r)
{
    return {float(r.x()), float(r.y()), float(r.width()), float(r.height())};
}

// Shown when a command needs the layer visible (Mischief refuses too).
inline QString hiddenLayerText()
{
    return QCoreApplication::translate("DocCanvas", "The selected layer is hidden; show it to do that");
}
