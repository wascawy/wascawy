.pragma library
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Wascawy's own line icons: SVG path data on a 24 × 24 grid, stroked.
var zoom = "M16 10a6 6 0 1 1-12 0a6 6 0 1 1 12 0M14.4 14.4L20 20"
var pan = "M12 3v18M3 12h18M9.5 5.5L12 3l2.5 2.5M9.5 18.5L12 21l2.5-2.5M5.5 9.5L3 12l2.5 2.5M18.5 9.5L21 12l-2.5 2.5"
var rotate = "M18.5 9A7 7 0 1 0 19 13M19 4v5h-5M12 12h.01"
var brush = "M6 18l1.5-4.5L16.5 4.5a1.4 1.4 0 0 1 2 0l1 1a1.4 1.4 0 0 1 0 2L10.5 16.5zM14.5 6.5l3 3M7.5 13.5l3 3M3 21h13"
var eraser = "M9 18L4.5 13.5L13 5l6.5 6.5L13 18zM8.5 9.5l6 6M5 21h14"
var eyedropper = "M5 19.5l1-3.5L13 9l2 2-7 7zM13 9l-1-1 1.5-1.5 1 1L17 5a1.8 1.8 0 0 1 2.5 2.5L17 10l1 1-1.5 1.5-1-1"
var shapes = "M7 4h13v13H7zM4 8v12h12"
var shapeLine = "M5 19L19 5"
var shapeRect = "M4 7h16v10H4z"
var shapeEllipse = "M20 12c0 3-3.6 5.5-8 5.5S4 15 4 12s3.6-5.5 8-5.5S20 9 20 12z"
var shapePolyline = "M4 18l5-10 5 7 6-10"
var shapePolygon = "M12 4l8 6-3 9H7l-3-9z"
var select = "M4 4h3M10 4h4M17 4h3v3M20 10v4M20 17v3h-3M14 20h-4M7 20H4v-3M4 14v-4M4 7V4"
var undo = "M8.5 5L4 9.5L8.5 14M4 9.5h10a5.5 5.5 0 0 1 0 11h-3"
var redo = "M15.5 5L20 9.5L15.5 14M20 9.5H10a5.5 5.5 0 0 0 0 11h3"
var plus = "M12 5v14M5 12h14"
var trash = "M5 7h14M10 7V4.5h4V7M7 7l1 13h8l1-13M10.5 10.5v6.5M13.5 10.5v6.5"
var eye = "M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6zM14.5 12a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0"
var eyeOff = "M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6zM4 4l16 16"
var layers = "M4 8h11v12H4zM8 8V4h12v12h-5"
var pin = "M12 21s-6.5-6.2-6.5-11.5a6.5 6.5 0 0 1 13 0C18.5 14.8 12 21 12 21zM14.3 9.5a2.3 2.3 0 1 1-4.6 0a2.3 2.3 0 1 1 4.6 0"
var goToPin = "M12 16s-4.5-4.2-4.5-8a4.5 4.5 0 0 1 9 0c0 3.8-4.5 8-4.5 8zM8 14H4l-1.5 6h19L20 14h-4"
var first = "M6 6v12M18 6l-6 6 6 6M13 6l-6 6 6 6"
var prev = "M15 6l-6 6 6 6"
var next = "M9 6l6 6-6 6"
var last = "M18 6v12M6 6l6 6-6 6M11 6l6 6-6 6"
var up = "M7 14.5l5-5 5 5"
var down = "M7 9.5l5 5 5-5"
// Panel corner buttons: an arrow into the top-right corner (grow) or out
// to the bottom-left (shrink); mirrored for panels whose button is on the left.
var expand = "M11 4h9v9M20 4L8 16"
var collapse = "M4 11v9h9M4 20L16 8"
var fit = "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5M5 5l5 5M19 5l-5 5M19 19l-5-5M5 19l5-5"
var mergeDown = "M12 4v11M8 11l4 4 4-4M5 20h14"
var clearLayer = "M9 18L4.5 13.5L13 5l6.5 6.5L13 18zM8.5 9.5l6 6M5 21h14"
var paper = "M5 4h14v16H5z"
var dots = "M5 12h.01M12 12h.01M19 12h.01"
var polyline = "M5 6h14L5 18h14"
var line = "M5 19L19 5"
var ellipse = "M20 12a8 8 0 1 1-16 0a8 8 0 1 1 16 0"
var rect = "M5 5h14v14H5z"
var chevronDown = "M8 10l4 4 4-4"
// The menu button (Linux, Windows; macOS has its menu bar).
var menu = "M4 7h16M4 12h16M4 17h16"
// Playback: play, pause, and leave.
var play = "M8 5.5v13l10.5-6.5z"
var pause = "M9 6v12M15 6v12"
var close = "M6.5 6.5l11 11M17.5 6.5l-11 11"
// Playback's camera following the artist: a viewfinder on a stroke.
var follow = "M4 8V4h4M16 4h4v4M20 16v4h-4M8 20H4v-4M8.5 14.5c1.5-3 4.5-5 7-5"
