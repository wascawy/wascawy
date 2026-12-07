// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// macOS adds Writing Tools, AutoFill, Start Dictation and Emoji & Symbols to
// any menu titled "Edit". Mischief's Edit menu has none of them, so they're
// removed: dictation and the character palette have documented switches,
// the other two are taken out each time a menu opens.

#include <QtGlobal>

#ifdef Q_OS_MACOS
void macMenuInstall();
#else
inline void macMenuInstall() {}
#endif
