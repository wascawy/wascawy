// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "fileopener.h"

#include <QFileOpenEvent>

#include <utility>

void FileOpener::setReady()
{
    m_ready = true;
    if (m_pending.isValid())
        emit requested(std::exchange(m_pending, QUrl()));
}

bool FileOpener::eventFilter(QObject *watched, QEvent *event)
{
    if (event->type() != QEvent::FileOpen)
        return QObject::eventFilter(watched, event);
    const QUrl url = static_cast<QFileOpenEvent *>(event)->url();
    if (m_ready)
        emit requested(url);
    else
        m_pending = url; // the drawing opens one file: keep the latest
    return true;
}
