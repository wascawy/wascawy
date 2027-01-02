// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: documents and files (new, open on a worker thread, save,
// Save Selection As), and image export and import.

#include "doccanvas.h"
#include "doccanvas_p.h"
#include "thumbnails.h"
#include "exportimage.h"

#include <QCoreApplication>
#include <QDebug>
#include <QFile>
#include <QFileInfo>
#include <QSaveFile>
#include <QThreadPool>

#include <memory>
#include <optional>

namespace {

// The URL for a path from localPath (Open Recent, the save path).
QUrl fileUrl(const QString &path)
{
    const QUrl url(path);
    if (url.scheme() == QLatin1String("content"))
        return url;
    return QUrl::fromLocalFile(QFileInfo(path).absoluteFilePath());
}

// Adds the extension to plain files; a content:// URI is a document the
// file dialog already created, so it's left as it is. So is any file on
// iOS: the picker grants access to the one file it returns, not to another
// name beside it (writing there fails with "Operation not permitted").
QString withSuffix(const QUrl &url, const QString &path, QLatin1String suffix)
{
#ifdef Q_OS_IOS
    Q_UNUSED(url);
    Q_UNUSED(suffix);
    return path;
#else
    if (!url.isLocalFile() || path.endsWith(suffix, Qt::CaseInsensitive))
        return path;
    return path + suffix;
#endif
}

// The engine's errors are "<code>: <details>" (crates/ffi): the message
// shown is the code's, translated; the English details go to the log.
QString bridgeErrorText(const rust::Error &e)
{
    const QString error = QString::fromUtf8(e.what());
    const qsizetype colon = error.indexOf(QLatin1String(": "));
    const QString code = colon < 0 ? error : error.left(colon);
    if (colon >= 0)
        qWarning().noquote() << error;
    // Opening: the reason in "Couldn't open <file>: <reason>".
    if (code == QLatin1String("not-art"))
        return QCoreApplication::translate("DocCanvas", "it isn't a Mischief drawing");
    if (code == QLatin1String("unknown-version"))
        return QCoreApplication::translate("DocCanvas", "it was saved in a version of the format Wascawy doesn't know");
    if (code == QLatin1String("damaged"))
        return QCoreApplication::translate("DocCanvas", "it's damaged, or uses parts of the format Wascawy can't read yet");
    // Importing: Mischief's messages.
    if (code == QLatin1String("too-many-layers"))
        return QCoreApplication::translate("DocCanvas", "The number of available layers has been exceeded");
    if (code == QLatin1String("unsupported-image"))
        return QCoreApplication::translate("DocCanvas", "An unsupported image file has been selected");
    return error; // a code this doesn't know yet: as it is
}

std::optional<QByteArray> readFile(const QString &path, QString *error)
{
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly)) {
        *error = QFileInfo(path).fileName() + QStringLiteral(": ") + file.errorString();
        return std::nullopt;
    }
    return file.readAll();
}

// Writes to a temporary file first, so a failed save can't truncate an
// existing drawing, where the storage allows it. Otherwise the file is
// written directly: content:// URIs on Android, and files the system's
// picker grants on iOS (and in the macOS sandbox), where access covers the
// file but not its folder. QSaveFile's own fallback only covers EACCES;
// the sandbox refuses the temporary file with EPERM.
bool writeFile(const QString &path, const rust::Vec<uint8_t> &bytes, QString *error)
{
    const auto data = reinterpret_cast<const char *>(bytes.data());
    const auto size = qint64(bytes.size());
    QSaveFile file(path);
    file.setDirectWriteFallback(true);
    if (file.open(QIODevice::WriteOnly)) {
        if (file.write(data, size) == size && file.commit())
            return true;
        *error = QFileInfo(path).fileName() + QStringLiteral(": ") + file.errorString();
        return false;
    }
    QFile direct(path);
    if (!direct.open(QIODevice::WriteOnly | QIODevice::Truncate) || direct.write(data, size) != size
        || !direct.flush()) {
        // The first error says more (why there's no temporary file).
        *error = QFileInfo(path).fileName() + QStringLiteral(": ") + file.errorString();
        return false;
    }
    return true;
}

} // namespace

void DocCanvas::setEditor(rust::Box<wy::Editor> editor, const QString &name)
{
    stopPlayback();
    m_editor = std::move(editor);
    ++m_editorGeneration;
    ThumbnailStore::instance().keepOnly(m_editorGeneration);
    m_thumbSigs.clear();
    m_thumbRevs.clear();
    ++m_thumbRevision;
    emit thumbnailsChanged();
    m_thumbTimer->start();
    stopGlide();
    m_docView = Affine2::from(m_editor->saved_view());
    m_user = {};
    limitZoom(outputCentre());
    m_brushZoomFrom = zoom();
    m_drag = Drag::None;
    m_selection = {};
    m_moving = false;
    m_shapePending = false; // it belonged to the old document
    emit selectionChanged();
    m_modified = false;
    m_name = name;
    applyTool();
    // What the engine couldn't show or had to repair: the details (in
    // English) go to the log, and the status says so once.
    const rust::Vec<rust::String> warnings = m_editor->editor_warnings();
    for (const auto &w : warnings)
        qWarning().noquote() << "note:" << str(w);
    setStatus(warnings.empty() ? QString() : tr("Some parts of this drawing may not look as they do in Mischief"));
    emit savePathChanged();
    emit documentChanged();
    emit viewChanged();
    update();
}

void DocCanvas::newDocument()
{
    ++m_openRequest; // a file still opening no longer replaces this
    m_savePath = QUrl();
    setEditor(wy::new_editor(), QString());
}

// Opens on a worker thread (decompressing and replaying a big drawing
// takes a second or two); the window stays responsive meanwhile and the
// document is swapped in when it's ready. Only the latest request counts.
void DocCanvas::open(const QUrl &url)
{
    const QString path = localPath(url);
    const QString name = QFileInfo(path).fileName();
    const quint64 request = ++m_openRequest;
    setStatus(tr("Opening %1…").arg(name));
    QPointer<DocCanvas> self(this);
    QThreadPool::globalInstance()->start([self, request, path, name] {
        struct Result {
            std::optional<rust::Box<wy::Editor>> editor;
            QString error;
        };
        auto result = std::make_shared<Result>();
        try {
            QString error;
            if (const std::optional<QByteArray> data = readFile(path, &error)) {
                result->editor.emplace(wy::editor_from_bytes(rust::Slice<const uint8_t>(
                    reinterpret_cast<const uint8_t *>(data->constData()), size_t(data->size()))));
            } else {
                result->error = DocCanvas::tr("Couldn't open: %1").arg(error);
            }
        } catch (const rust::Error &e) {
            //: %1 is the file's name, %2 why it couldn't be opened.
            result->error = DocCanvas::tr("Couldn't open %1: %2").arg(name, bridgeErrorText(e));
        }
        QCoreApplication *app = QCoreApplication::instance();
        if (!app)
            return;
        QMetaObject::invokeMethod(app, [self, request, path, name, result] {
            if (!self || request != self->m_openRequest)
                return;
            if (!result->editor) {
                self->setStatus(result->error);
                return;
            }
            // Opened files are only overwritten after an explicit Save As.
            self->m_savePath = QUrl();
            self->setEditor(std::move(*result->editor), name);
            emit self->fileUsed(fileUrl(path));
        }, Qt::QueuedConnection);
    });
}

bool DocCanvas::saveAs(const QUrl &url)
{
    finishPendingShape();
    const QString path = withSuffix(url, localPath(url), QLatin1String(".art"));
    QString error;
    if (!writeFile(path, m_editor->save_bytes(toXf(view())), &error)) {
        setStatus(tr("Couldn't save: %1").arg(error));
        return false;
    }
    m_savePath = fileUrl(path);
    m_name = QFileInfo(path).fileName();
    m_modified = false;
    emit savePathChanged();
    emit documentChanged();
    emit fileUsed(m_savePath);
    setStatus(QString());
    return true;
}

bool DocCanvas::saveSelectionAs(const QUrl &url)
{
    if (m_selection.isEmpty() || m_moving)
        return false;
    const QString path = withSuffix(url, localPath(url), QLatin1String(".art"));
    const rust::Vec<uint8_t> bytes = m_editor->selection_bytes(toXf(view()), rectOf(m_selection));
    if (bytes.empty()) {
        flashStatus(tr("Nothing is in the selection"));
        return false;
    }
    QString error;
    if (!writeFile(path, bytes, &error)) {
        setStatus(tr("Couldn't save: %1").arg(error));
        return false;
    }
    emit fileUsed(fileUrl(path));
    // Mischief: "Saving selection does not save pins. Sorry."
    if (!m_editor->pins().empty())
        flashStatus(tr("Saved without pins: they aren't saved with a selection"));
    return true;
}

QSize DocCanvas::exportSize() const
{
    const QPointF s = toOutput({width(), 0});
    return QSize(qRound(s.x()), qRound(s.y()));
}

bool DocCanvas::exportImage(const QUrl &url, int w, int h)
{
    if (m_moving)
        finishSelection();
    finishPendingShape();
    const QSize window = exportSize();
    if (w <= 0 || h <= 0 || window.isEmpty())
        return false;
    QString path = localPath(url);
    // QFileInfo gives a content:// URI's display name, so its suffix too.
    const QString suffix = QFileInfo(path).suffix().toLower();
    const bool jpeg = suffix == QLatin1String("jpg") || suffix == QLatin1String("jpeg");
    if (!jpeg && suffix != QLatin1String("png") && url.isLocalFile())
        path += QLatin1String(".png");
    QString error;
    const Affine2 v = Affine2::scale(double(w) / window.width()) * view();
    QImage img = renderSceneImage(m_editor->snapshot(), &v, QSize(w, h), &error);
    if (img.isNull()) {
        setStatus(tr("Couldn't export: %1").arg(error));
        return false;
    }
    // Quality 95 for JPEG; PNG keeps Qt's default compression (its
    // "quality" is the inverse of compression). The paper is opaque, so
    // JPEG's lack of alpha doesn't matter.
    if (!img.save(path, jpeg ? "JPEG" : "PNG", jpeg ? 95 : -1)) {
        setStatus(tr("Couldn't write %1").arg(path));
        return false;
    }
    flashStatus(tr("Exported %1").arg(QFileInfo(path).fileName()));
    return true;
}

void DocCanvas::importImage(const QUrl &url)
{
    const QString path = localPath(url);
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly)) {
        setStatus(tr("Couldn't open %1").arg(QFileInfo(path).fileName()));
        return;
    }
    if (file.size() > 140000000) { // Mischief's limit
        flashStatus(tr("The image file is too large!"));
        return;
    }
    const QByteArray data = file.readAll();
    finishPolyline(true);
    finishSelection();
    // Centred in the window (shrunk to 95% of it if larger), like Mischief.
    const QSize window = exportSize();
    wy::Rgba at{};
    try {
        at = m_editor->import_image(toXf(view()),
                                    rust::Slice<const uint8_t>(reinterpret_cast<const uint8_t *>(data.constData()),
                                                               size_t(data.size())),
                                    float(window.width()), float(window.height()));
    } catch (const rust::Error &e) {
        flashStatus(bridgeErrorText(e));
        return;
    }
    // Placed with the selection handles (Mischief's place-image mode).
    m_modeBeforePlacing = m_mode;
    if (m_mode != 9) {
        m_mode = 9;
        emit modeChanged();
    }
    m_placing = m_moving = true;
    m_box0 = m_box = Box{QPointF(at.r, at.g), QSizeF(at.b, at.a), 0};
    m_selection = QRectF(at.r - at.b / 2, at.g - at.a / 2, at.b, at.a);
    emit selectionChanged();
    edited();
}
