.pragma library
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Numbers in fields, in the system's format (Qt.locale(): QLocale's
// default, the system's even when Preferences picks another language):
// "2,5" in German, "2.5" in English. No group separators, so a field's
// text reads back as the same number.

// `x` with `decimals` decimal places; with `trim`, without trailing zeros
// ("72" rather than "72.00").
function text(x, decimals, trim) {
    let s = Number(x).toFixed(decimals)
    if (trim && s.indexOf(".") >= 0)
        s = s.replace(/\.?0+$/, "")
    return s.replace(".", Qt.locale().decimalPoint)
}

// A number typed in a field, with the system's decimal point or "." (a
// German "2.5" is 2.5 too). Units and percent signs around it are
// ignored ("100 %"). NaN if it isn't a number.
function parse(t) {
    const point = Qt.locale().decimalPoint
    let s = String(t).replace(/\s/g, "")
    if (point !== ".")
        s = s.split(point).join(".")
    s = s.replace(/[^0-9.,\-]/g, "")
    return s === "" ? NaN : Number(s)
}
