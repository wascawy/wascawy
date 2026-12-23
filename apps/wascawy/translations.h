// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

#include <QObject>
#include <QTranslator>
#include <QVariantList>

// The UI language: the system's (the default) or the one chosen in
// Preferences, kept in the settings as preferences/language. Installs
// Wascawy's translation (:/i18n/wascawy_<lang>.qm) and Qt's own; QML
// retranslates on its own when they change (QQmlApplicationEngine
// handles the LanguageChange event). Number formats follow the system
// either way.
class Translations : public QObject
{
    Q_OBJECT
    // "" for the system's languages, else a locale name such as "en_AU".
    Q_PROPERTY(QString language READ language WRITE setLanguage NOTIFY languageChanged)
    // The choices besides the system's: [{ code, name }], the source
    // language (US English) first, each named in its own language.
    Q_PROPERTY(QVariantList languages READ languages CONSTANT)

public:
    explicit Translations(QObject *parent = nullptr);

    QString language() const { return m_language; }
    void setLanguage(const QString &language);
    QVariantList languages() const;

signals:
    void languageChanged();

private:
    void install();

    QString m_language;
    QTranslator m_plurals; // English plural forms (the source has none)
    QTranslator m_app;
    QTranslator m_qt;
};
