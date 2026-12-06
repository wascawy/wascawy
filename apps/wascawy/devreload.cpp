// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "devreload.h"

#include <QDir>
#include <QQmlEngine>

DevReload::DevReload(QQmlEngine *engine, const QString &dir)
    : m_engine(engine)
    , m_dir(dir)
{
    // Editors often save by replacing the file, which drops it from the
    // watcher, so watch the folder too and re-add files after each change.
    m_debounce.setSingleShot(true);
    m_debounce.setInterval(150);
    connect(&m_debounce, &QTimer::timeout, this, [this] {
        rewatch();
        emit changed();
    });
    connect(&m_watcher, &QFileSystemWatcher::fileChanged, &m_debounce, qOverload<>(&QTimer::start));
    connect(&m_watcher, &QFileSystemWatcher::directoryChanged, &m_debounce, qOverload<>(&QTimer::start));
    rewatch();
}

void DevReload::rewatch()
{
    if (!m_watcher.files().isEmpty())
        m_watcher.removePaths(m_watcher.files());
    if (m_watcher.directories().isEmpty())
        m_watcher.addPath(m_dir);
    const QDir d(m_dir);
    for (const QString &f : d.entryList({QStringLiteral("*.qml"), QStringLiteral("*.js")}, QDir::Files))
        m_watcher.addPath(d.filePath(f));
}

void DevReload::clearCache()
{
    m_engine->clearComponentCache();
}
