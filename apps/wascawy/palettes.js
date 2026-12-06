.pragma library
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Colour palettes, as in Mischief (GUIColorPaletteGroup): up to 8, each 18
// swatches (2 rows of 9), named "Swatch_N" by default. Pure functions on
// lists of { name, colors } (colours as "#rrggbb", "" for an empty swatch);
// each returns a new list.

var size = 18
var max = 8

function empty(name) {
    var colors = []
    for (var i = 0; i < size; ++i)
        colors.push("")
    return { name: name, colors: colors }
}

// The first free "Swatch_N", counting up from the number of palettes + 1.
function newName(list) {
    for (var n = list.length + 1; ; ++n) {
        var name = "Swatch_" + n
        if (!list.some(function (p) { return p.name === name }))
            return name
    }
}

// Adds an empty palette (unchanged at the limit).
function add(list) {
    return list.length >= max ? list : list.concat([empty(newName(list))])
}

// Removes palette i; removing the only one leaves a new empty one.
function remove(list, i) {
    var out = list.filter(function (_, j) { return j !== i })
    return out.length > 0 ? out : [empty(newName([]))]
}

// Which palette is active after removing palette i.
function activeAfterRemove(active, i, count) {
    return Math.max(0, Math.min(i < active ? active - 1 : active, count - 1))
}

function rename(list, i, name) {
    var t = String(name).trim()
    if (t === "")
        return list
    return list.map(function (p, j) { return j === i ? { name: t, colors: p.colors } : p })
}

function setColor(list, palette, i, color) {
    return list.map(function (p, j) {
        if (j !== palette)
            return p
        var colors = p.colors.slice()
        colors[i] = color
        return { name: p.name, colors: colors }
    })
}

// Saved palettes (JSON), or the single list of swatches saved before
// palettes existed as the first one; never an empty list.
function load(palettesJson, oldSwatchesJson) {
    var list = []
    try {
        if (palettesJson)
            list = JSON.parse(palettesJson)
        else if (oldSwatchesJson) {
            var old = JSON.parse(oldSwatchesJson)
            var p = empty("Swatch_1")
            for (var i = 0; i < size; ++i)
                p.colors[i] = old[i] || ""
            list = [p]
        }
    } catch (e) {
        console.warn("ignoring saved palettes:", e)
        list = []
    }
    list = list.filter(function (p) { return p && Array.isArray(p.colors) }).slice(0, max).map(function (p) {
        var q = empty(String(p.name || "Swatch"))
        for (var i = 0; i < size; ++i)
            q.colors[i] = typeof p.colors[i] === "string" ? p.colors[i] : ""
        return q
    })
    return list.length > 0 ? list : [empty("Swatch_1")]
}
