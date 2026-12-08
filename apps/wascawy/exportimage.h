// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// Rendering a scene into an image offscreen, for File ▸ Export and the
// command line's --export: its own QRhi, so it doesn't touch the window's.

#include <QImage>
#include <QSize>
#include <QString>

#include <memory>

#include "scenerenderer.h"

// `scene` seen through `canvasToOutput` (or its saved view if null) as a
// `size` image. A null image, with `error` set, if it can't be drawn.
QImage renderSceneImage(rust::Box<wy::Scene> scene, const Affine2 *canvasToOutput, QSize size, QString *error);

class QOffscreenSurface;
class QRhi;

// A QRhi for drawing offscreen, on the backend Qt Quick uses for the
// window: Metal on Apple platforms, Direct3D 11 on Windows, OpenGL
// elsewhere. OpenGL needs a surface, which must outlive the QRhi (the
// backend makes it current while tearing down): `surface` holds it.
// Null if no GPU context can be made.
std::unique_ptr<QRhi> createOffscreenRhi(std::unique_ptr<QOffscreenSurface> *surface);
