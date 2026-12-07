// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "androidback.h"

#include <QCoreApplication>
#include <QGuiApplication>
#include <QJniObject>
#include <QKeyEvent>
#include <QQuickItem>
#include <QQuickWindow>

namespace {

// Qt Quick Controls' overlay, a child of the window's root item, is only
// visible while a popup is open.
bool popupOpen(QObject *target)
{
    QQuickWindow *w = qobject_cast<QQuickWindow *>(target);
    if (!w) {
        if (auto *item = qobject_cast<QQuickItem *>(target))
            w = item->window();
    }
    if (!w)
        w = qobject_cast<QQuickWindow *>(QGuiApplication::focusWindow());
    if (!w)
        return false;
    for (QQuickItem *c : w->contentItem()->childItems())
        if (c->isVisible() && c->inherits("QQuickOverlay"))
            return true;
    return false;
}

class BackFilter : public QObject
{
public:
    using QObject::QObject;

protected:
    bool eventFilter(QObject *watched, QEvent *e) override
    {
        if (e->type() != QEvent::KeyPress && e->type() != QEvent::KeyRelease)
            return false;
        auto *k = static_cast<QKeyEvent *>(e);
        if (k->key() != Qt::Key_Back)
            return false;
        // The press decides: a popup closes on it, and its release then
        // goes through untouched.
        if (e->type() == QEvent::KeyPress) {
            m_forPopup = popupOpen(watched);
            if (m_forPopup)
                return false;
            k->accept();
            return true;
        }
        if (m_forPopup || k->isAutoRepeat())
            return false;
        k->accept();
        QNativeInterface::QAndroidApplication::runOnAndroidMainThread([] {
            QJniObject activity = QNativeInterface::QAndroidApplication::context();
            activity.callMethod<jboolean>("moveTaskToBack", jboolean(true));
        });
        return true;
    }

private:
    bool m_forPopup = false;
};

} // namespace

void androidBackInstall()
{
    qApp->installEventFilter(new BackFilter(qApp));
}
