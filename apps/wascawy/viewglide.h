// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// The path from one view to another that a two-finger gesture would take,
// for gliding to a pin.
//
// Seen on screen, the change from view `from` to view `to` is
// Δ = to · from⁻¹. Between views that are both mirrored or both not, Δ is a
// similarity: z ↦ a·z + b in complex numbers (output pixels), where
// a = s·e^{iθ} turns by θ and scales by s. Unless it only slides (a = 1),
// it turns and zooms about the one point it leaves where it is,
// f = b / (1 − a), as fingers that pinch and twist about a spot do. Part t
// of the way along, the view has made the fraction t of the turn and of
// the zoom on a log scale, about the same point:
// Δₜ(z) = f + aᵗ·(z − f) (a slide moves the fraction t of the way).
// This is the straight path in the group of similarities, so gliding half
// way and then on gives the same views as gliding the whole way.

#include "scenerenderer.h"

#include <QPointF>

#include <cmath>
#include <complex>
#include <optional>

class ViewGlide
{
public:
    // Empty when no gesture gets there: one view mirrored and the other
    // not, or a view that is skewed or stretched.
    static std::optional<ViewGlide> between(const Affine2 &from, const Affine2 &to)
    {
        const Affine2 d = to * from.inverse();
        const double size = std::abs(d.a) + std::abs(d.b) + std::abs(d.c) + std::abs(d.d);
        if (!(size > 0) || !std::isfinite(size) || !std::isfinite(d.tx) || !std::isfinite(d.ty))
            return std::nullopt;
        if (std::abs(d.a - d.d) > 1e-6 * size || std::abs(d.b + d.c) > 1e-6 * size)
            return std::nullopt;
        ViewGlide g;
        g.m_from = from;
        g.m_a = {(d.a + d.d) / 2, (d.b - d.c) / 2};
        g.m_b = {d.tx, d.ty};
        g.m_log = std::log(g.m_a); // the turn the short way round, |θ| ≤ π
        return g;
    }

    // The view part `t` of the way (0 `from`, 1 `to`).
    Affine2 at(double t) const
    {
        const std::complex<double> at = std::exp(t * m_log);
        // b·(aᵗ − 1)/(a − 1), which tends to t·b as a tends to 1.
        const std::complex<double> bt =
            std::abs(m_log) < 1e-9 ? t * m_b : m_b * (at - 1.0) / (m_a - 1.0);
        return Affine2{at.real(), at.imag(), -at.imag(), at.real(), bt.real(), bt.imag()} * m_from;
    }

    // How far it goes, for timing: the zoom (in e-folds), the turn
    // (radians) and how far the canvas point at `centre` slides on screen,
    // in units of `span` (output pixels; the window's diagonal), at the
    // zoom half way.
    double length(QPointF centre, double span) const
    {
        const Affine2 to = at(1);
        const Affine2 p = m_from.inverse(), q = to.inverse();
        const double dx = (q.a * centre.x() + q.c * centre.y() + q.tx) - (p.a * centre.x() + p.c * centre.y() + p.tx);
        const double dy = (q.b * centre.x() + q.d * centre.y() + q.ty) - (p.b * centre.x() + p.d * centre.y() + p.ty);
        const double slide = std::hypot(dx, dy) * std::sqrt(m_from.uniformScale() * to.uniformScale());
        return std::abs(m_log.real()) + std::abs(m_log.imag()) + (span > 0 ? slide / span : 0);
    }

private:
    ViewGlide() = default;
    Affine2 m_from;
    std::complex<double> m_a, m_b, m_log;
};
