// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// QML tests of the app's QML (tst_*.qml beside this file), run on copies
// of the QML with stand-ins for its C++ types (stubs/). WASCAWY_TAB_FOCUS
// sets how far Tab reaches, so both kinds of platform are tested
// everywhere: "text" as on macOS by default (text fields and lists only),
// "all" as on Linux.

#include <QGuiApplication>
#include <QStyleHints>
#include <QtQuickTest>

class Setup : public QObject
{
    Q_OBJECT

public slots:
    void applicationAvailable()
    {
        const QByteArray mode = qgetenv("WASCAWY_TAB_FOCUS");
        if (mode == "text")
            QGuiApplication::styleHints()->setTabFocusBehavior(
                Qt::TabFocusBehavior(Qt::TabFocusTextControls | Qt::TabFocusListControls));
        else if (mode == "all")
            QGuiApplication::styleHints()->setTabFocusBehavior(Qt::TabFocusAllControls);
    }
};

QUICK_TEST_MAIN_WITH_SETUP(wascawy_qml, Setup)

#include "tst_qml.moc"
