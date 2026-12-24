// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "pressurecurve.h"

#include "rust/cxx.h"
#include "wy_bridge/lib.h"

#include <algorithm>
#include <vector>

namespace {
std::vector<float> flat(const QVariantList &points)
{
    std::vector<float> v;
    v.reserve(points.size());
    for (const QVariant &p : points)
        v.push_back(p.toFloat());
    return v;
}
} // namespace

QVariantList PressureCurveTools::normalized(const QVariantList &points)
{
    const std::vector<float> v = flat(points);
    QVariantList out;
    for (float f : wy::pressure_curve_points(rust::Slice<const float>(v.data(), v.size())))
        out.append(double(f));
    return out;
}

QVariantList PressureCurveTools::samples(const QVariantList &points, int n)
{
    const std::vector<float> v = flat(points);
    const rust::Vec<float> table = wy::pressure_curve_table(rust::Slice<const float>(v.data(), v.size()));
    const rust::Slice<const float> t(table.data(), table.size());
    n = std::clamp(n, 2, 4096);
    QVariantList out;
    out.reserve(n);
    for (int i = 0; i < n; ++i)
        out.append(double(wy::map_pressure(t, float(i) / float(n - 1))));
    return out;
}
