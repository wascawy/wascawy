// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "translations.h"

#include <QCoreApplication>
#include <QDir>
#include <QLibraryInfo>
#include <QLocale>
#include <QSettings>

#include <algorithm>

namespace {

const QString kDir = QStringLiteral(":/i18n");
const QString kKey = QStringLiteral("preferences/language");
// The source strings are US English; wascawy_en.qm holds only their
// plural forms (CMakeLists.txt, PLURALS_TS_FILE).
const QString kSource = QStringLiteral("en_US");
const QString kPlurals = QStringLiteral(":/i18n/wascawy_en.qm");

// A language's name in that language, capitalised for a list ("Deutsch",
// "Français", "Australian English").
QString nativeName(const QString &code)
{
    const QString name = QLocale(code).nativeLanguageName();
    return name.isEmpty() ? code : name.left(1).toUpper() + name.mid(1);
}

} // namespace

Translations::Translations(QObject *parent)
    : QObject(parent)
{
    m_language = QSettings().value(kKey).toString();
    install();
}

void Translations::setLanguage(const QString &language)
{
    if (language == m_language)
        return;
    m_language = language;
    QSettings settings;
    if (language.isEmpty())
        settings.remove(kKey);
    else
        settings.setValue(kKey, language);
    install();
    emit languageChanged();
}

QVariantList Translations::languages() const
{
    QStringList codes;
    for (const QString &file : QDir(kDir).entryList({QStringLiteral("wascawy_*.qm")}, QDir::Files)) {
        const QString code = file.mid(8, file.size() - 8 - 3); // wascawy_<code>.qm
        if (code != QLatin1String("en"))
            codes << code;
    }
    std::sort(codes.begin(), codes.end(),
              [](const QString &a, const QString &b) { return nativeName(a).localeAwareCompare(nativeName(b)) < 0; });
    codes.prepend(kSource);

    QVariantList out;
    for (const QString &code : codes) {
        QString name = nativeName(code);
        // Two of one language ("Português" for Brazil and Portugal): add the
        // country.
        const auto same = std::count_if(codes.begin(), codes.end(),
                                        [&](const QString &c) { return nativeName(c) == name; });
        if (same > 1)
            name += QStringLiteral(" (%1)").arg(QLocale(code).nativeTerritoryName());
        out << QVariantMap{{QStringLiteral("code"), code}, {QStringLiteral("name"), name}};
    }
    return out;
}

void Translations::install()
{
    for (QTranslator *t : {&m_plurals, &m_app, &m_qt})
        QCoreApplication::removeTranslator(t);

    // The system's preferred languages in order, or the one chosen. A
    // locale tries each of its UI languages (en_AU, then en), so a system
    // preferring a language Wascawy lacks gets the next one it has.
    const QLocale locale = m_language.isEmpty() ? QLocale::system() : QLocale(m_language);

    // Translators installed later are searched first, so the plural forms
    // come first: strings a translation lacks fall back to them.
    if (m_plurals.load(kPlurals))
        QCoreApplication::installTranslator(&m_plurals);
    // US English, or a system without a translation, ends at wascawy_en
    // (the plural forms), already installed.
    if (m_app.load(locale, QStringLiteral("wascawy"), QStringLiteral("_"), kDir)
        && m_app.filePath() != kPlurals)
        QCoreApplication::installTranslator(&m_app);
    // Qt's own strings (standard dialog buttons and the like), where the
    // build ships them.
    if (m_qt.load(locale, QStringLiteral("qt"), QStringLiteral("_"),
                  QLibraryInfo::path(QLibraryInfo::TranslationsPath)))
        QCoreApplication::installTranslator(&m_qt);
}
