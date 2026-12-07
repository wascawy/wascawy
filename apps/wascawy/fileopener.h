// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// Files the system asks Wascawy to open. On macOS, Finder sends them as
// QFileOpenEvent (double-click, Open With, dropping on the Dock icon)
// rather than as arguments, and when that starts the app the event can
// arrive before the window is ready. Installed as an application event
// filter: it keeps the latest file until QML calls setReady(), then emits
// requested() for it and for each later one.

#include <QObject>
#include <QUrl>

class FileOpener : public QObject
{
    Q_OBJECT
public:
    using QObject::QObject;

    Q_INVOKABLE void setReady();

signals:
    void requested(const QUrl &url);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    bool m_ready = false;
    QUrl m_pending;
};
