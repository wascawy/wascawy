#pragma once

// Dev mode: with KURRAWONG_QML_DIR set to the source folder (apps/kurrawong),
// watches the panel QML and scripts there and emits changed() on save, so
// Main.qml can reload the panels without rebuilding. Off unless the
// variable is set.

#include <QFileSystemWatcher>
#include <QObject>
#include <QTimer>

class QQmlEngine;

class DevReload : public QObject
{
    Q_OBJECT
public:
    DevReload(QQmlEngine *engine, const QString &dir);

    Q_INVOKABLE void clearCache();

signals:
    void changed();

private:
    void rewatch();

    QQmlEngine *m_engine;
    QString m_dir;
    QFileSystemWatcher m_watcher;
    QTimer m_debounce;
};
