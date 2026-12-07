// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

#include <QtGlobal>

// Android's Back button. Qt Quick popups (menus, dialogs) close on it by
// themselves; with none open, Qt would finish the activity and quit,
// losing an unsaved drawing. Instead the app goes to the background, as
// Home does, and keeps the document.

#ifdef Q_OS_ANDROID
void androidBackInstall();
#else
inline void androidBackInstall() {}
#endif
