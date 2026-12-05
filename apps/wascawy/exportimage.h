#pragma once

// Rendering a scene into an image offscreen, for File ▸ Export and the
// command line's --export: its own QRhi, so it doesn't touch the window's.

#include <QImage>
#include <QSize>
#include <QString>

#include "scenerenderer.h"

// `scene` seen through `canvasToOutput` (or its saved view if null) as a
// `size` image. A null image, with `error` set, if it can't be drawn.
QImage renderSceneImage(rust::Box<wy::Scene> scene, const Affine2 *canvasToOutput, QSize size, QString *error);
