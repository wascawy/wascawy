// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

#include <QFile>
#include <QObject>
#include <QtQml/qqmlregistration.h>

// Help ▸ Licences: LICENCES.txt (packaging/licences.py), built into the app
// as a resource. Read when the sheet opens, not kept.
class Licences : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

public:
    using QObject::QObject;

    Q_INVOKABLE static QString text()
    {
        QFile file(QStringLiteral(":/LICENCES.txt"));
        if (!file.open(QIODevice::ReadOnly))
            return QStringLiteral("The licences file is missing from this build.");
        return QString::fromUtf8(file.readAll());
    }
};
