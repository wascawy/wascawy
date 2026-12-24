// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

#include <QObject>
#include <QQmlEngine>
#include <QVariantList>

// The engine's pressure curve (crates/engine/src/pressure.rs) for QML, so
// the curve editor shows exactly the curve the canvas applies. Points are
// flat lists x0, y0, x1, y1, ...
class PressureCurveTools : public QObject
{
    Q_OBJECT
    QML_NAMED_ELEMENT(PressureCurve)
    QML_SINGLETON

public:
    using QObject::QObject;

    // The points the curve keeps (sorted, within 0..1, ends at x = 0 and
    // 1, never falling); an empty list gives the straight line [0, 0, 1, 1].
    Q_INVOKABLE static QVariantList normalized(const QVariantList &points);
    // The curve's output at `n` evenly spaced pressures 0..1.
    Q_INVOKABLE static QVariantList samples(const QVariantList &points, int n);
};
