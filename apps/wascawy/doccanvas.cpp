// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "doccanvas.h"
#include "macpen.h"
#include "thumbnails.h"
#include "exportimage.h"

#include <QColor>
#include <QCoreApplication>
#include <QNativeGestureEvent>
#include <QQuickWindow>
#include <QTabletEvent>
#include <QTimer>
#include <QDateTime>
#include <QElapsedTimer>
#include <QGuiApplication>
#include <QLineF>
#include <QtMath>

#include <QCursor>
#include <QFile>
#include <QPainter>
#include <QPixmap>
#include <QFileInfo>
#include <QSaveFile>
#include <QThreadPool>

#include <algorithm>
#include <cmath>
#include <memory>
#include <optional>

namespace {

wy::Xf toXf(const Affine2 &a)
{
    return {a.a, a.b, a.c, a.d, a.tx, a.ty};
}

QString str(const rust::String &s)
{
    return QString::fromUtf8(s.data(), qsizetype(s.size()));
}

// Files are read and written with QFile, not in Rust: on Android the file
// dialogs return content:// URIs, which only Qt can open.
QString localPath(const QUrl &url)
{
    return url.isLocalFile() ? url.toLocalFile() : url.toString();
}

// The URL for a path from localPath (Open Recent, the save path).
QUrl fileUrl(const QString &path)
{
    const QUrl url(path);
    if (url.scheme() == QLatin1String("content"))
        return url;
    return QUrl::fromLocalFile(QFileInfo(path).absoluteFilePath());
}

// Adds the extension to plain files; a content:// URI is a document the
// file dialog already created, so it's left as it is.
QString withSuffix(const QUrl &url, const QString &path, QLatin1String suffix)
{
    if (!url.isLocalFile() || path.endsWith(suffix, Qt::CaseInsensitive))
        return path;
    return path + suffix;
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

class DocCanvasRenderer : public QQuickRhiItemRenderer
{
public:
    // Big redraws (after a view change) are spread over frames of at most
    // this much drawing (see SceneRenderer::setFrameBudget), less on GPUs
    // that can't draw it in a frame (see SceneRenderer::adaptFrameBudget).
    static constexpr size_t kFrameBudget = 3'000'000;

    DocCanvasRenderer() { m_scene.setFrameBudget(m_budget); }

    void initialize(QRhiCommandBuffer *) override {}

    void synchronize(QQuickRhiItem *item) override
    {
        // The GUI thread is blocked here, so reading the editor is safe.
        // Only what changed since the last frame is sent to the GPU.
        auto *canvas = static_cast<DocCanvas *>(item);
        QRhi *rhi = item->window() ? item->window()->rhi() : nullptr;
        if (!rhi) {
            m_resync = true;
            return;
        }
        m_resync = false;
        m_scene.attach(rhi);
        const bool newDocument = canvas->m_editorGeneration != m_generation;
        m_generation = canvas->m_editorGeneration;
        m_scene.syncEditor(*canvas->m_editor, newDocument);
        m_view = canvas->view();
        m_scene.setLayerPreview(canvas->m_drag == DocCanvas::Drag::Layer ? int(canvas->m_editor->active_layer()) : -1,
                                canvas->m_layerPreview);
        if (canvas->m_pickPending) {
            m_pick = canvas->m_pickAt;
            m_canvas = canvas;
            canvas->m_pickPending = false;
        }
    }

    void render(QRhiCommandBuffer *cb) override
    {
        // While a redraw is spread over frames, the time from one frame to
        // the next (which waits for the GPU once it falls behind) sizes the
        // next frame's share.
        if (m_scene.redrawing() && m_frameClock.isValid()) {
            m_budget = SceneRenderer::adaptFrameBudget(m_budget, m_frameClock.nsecsElapsed(), kFrameBudget);
            m_scene.setFrameBudget(m_budget);
        }
        m_scene.render(rhi(), cb, renderTarget(), m_view);
        if (m_scene.redrawing())
            m_frameClock.restart();
        else
            m_frameClock.invalidate();
        if (m_pick && colorTexture())
            readPixel(cb, *m_pick);
        // Readbacks complete when the next frame starts, so a pick needs one.
        if (m_resync || m_scene.redrawing() || *m_readbacksPending > 0)
            update(); // the scene graph wasn't ready, a redraw continues, or a pick waits
    }

private:
    // Reads one pixel of what was just drawn (output pixel, y up) and
    // hands its colour to the canvas.
    void readPixel(QRhiCommandBuffer *cb, QPoint at)
    {
        m_pick.reset();
        const QSize size = colorTexture()->pixelSize();
        if (at.x() < 0 || at.y() < 0 || at.x() >= size.width() || at.y() >= size.height())
            return;
        QRhiReadbackDescription d(colorTexture());
        d.setRect(QRect(at.x(), size.height() - 1 - at.y(), 1, 1)); // rows top first
        auto result = std::make_shared<QRhiReadbackResult>();
        QPointer<DocCanvas> canvas = m_canvas;
        std::shared_ptr<int> pending = m_readbacksPending;
        ++*pending;
        result->completed = [result, canvas, pending] {
            --*pending; // on the render thread, like render()
            const QByteArray &px = result->data;
            if (px.size() < 4 || !canvas)
                return;
            QColor c;
            if (result->format == QRhiTexture::BGRA8)
                c = QColor(uchar(px[2]), uchar(px[1]), uchar(px[0]));
            else
                c = QColor(uchar(px[0]), uchar(px[1]), uchar(px[2]));
            QMetaObject::invokeMethod(canvas, [canvas, c] { if (canvas) emit canvas->colorPicked(c); },
                                      Qt::QueuedConnection);
        };
        m_readbacks.push_back(result); // kept until the frame completes
        if (m_readbacks.size() > 8)
            m_readbacks.erase(m_readbacks.begin());
        QRhiResourceUpdateBatch *u = rhi()->nextResourceUpdateBatch();
        u->readBackTexture(d, result.get());
        cb->resourceUpdate(u);
    }

    SceneRenderer m_scene;
    size_t m_budget = kFrameBudget;
    QElapsedTimer m_frameClock;
    std::optional<QPoint> m_pick;
    QPointer<DocCanvas> m_canvas;
    std::vector<std::shared_ptr<QRhiReadbackResult>> m_readbacks;
    std::shared_ptr<int> m_readbacksPending = std::make_shared<int>(0);
    Affine2 m_view;
    quint64 m_generation = ~0ull;
    bool m_resync = false;
};

DocCanvas::DocCanvas()
    : m_editor(wy::new_editor())
{
    setAcceptedMouseButtons(Qt::LeftButton | Qt::MiddleButton);
    setAcceptTouchEvents(true);
    setFlag(ItemAcceptsInputMethod, false);
    setFocus(true);
    m_name = QStringLiteral("Untitled");
    m_thumbTimer = new QTimer(this);
    m_thumbTimer->setSingleShot(true);
    m_thumbTimer->setInterval(300);
    connect(m_thumbTimer, &QTimer::timeout, this, &DocCanvas::updateThumbnails);
    m_thumbTimer->start();
    m_tool = {{QStringLiteral("kind"), 0},
              {QStringLiteral("color"), QColor(Qt::black)},
              {QStringLiteral("size"), 20.0},
              {QStringLiteral("sizeMin"), 1.0},
              {QStringLiteral("opacity"), 1.0},
              {QStringLiteral("opacityMin"), 0.0},
              {QStringLiteral("noise"), 0.0},
              {QStringLiteral("eraser"), false}};
    connect(this, &DocCanvas::modeChanged, this, &DocCanvas::updateCursor);
    connect(this, &DocCanvas::viewChanged, this, [this] {
        if (m_scaleBrush)
            applyTool();
    });
    applyTool();
}

DocCanvas::~DocCanvas()
{
    if (m_filteredWindow)
        m_filteredWindow->removeEventFilter(this);
}

QQuickRhiItemRenderer *DocCanvas::createRenderer()
{
    return new DocCanvasRenderer;
}

void DocCanvas::setStatus(const QString &s)
{
    if (s == m_status)
        return;
    m_status = s;
    emit statusChanged();
}

bool DocCanvas::canUndo() const { return m_editor->can_undo(); }
bool DocCanvas::canRedo() const { return m_editor->can_redo(); }

void DocCanvas::edited()
{
    m_modified = true;
    emit documentChanged();
    update();
    m_thumbTimer->start();
}

// ---- Thumbnails -------------------------------------------------------------

QString DocCanvas::thumbnailUrl(int layer) const
{
    const auto it = m_thumbRevs.find(layer);
    return QStringLiteral("image://thumb/%1/%2/%3")
        .arg(m_editorGeneration)
        .arg(layer)
        .arg(it == m_thumbRevs.end() ? 0 : it->second);
}

void DocCanvas::updateThumbnails()
{
    if (m_thumbBusy) {
        m_thumbAgain = true; // after the one in progress
        return;
    }
    const rust::Vec<uint64_t> sigs = m_editor->layer_signatures();
    std::vector<uint32_t> changed;
    for (uint32_t layer : m_editor->layer_order())
        if (layer < sigs.size() && (layer >= m_thumbSigs.size() || m_thumbSigs[layer] != sigs[layer]))
            changed.push_back(layer);
    if (changed.empty())
        return;
    m_thumbBusy = true;
    // The signatures these thumbnails will show (others keep theirs).
    auto shown = std::make_shared<std::vector<uint64_t>>(m_thumbSigs);
    shown->resize(sigs.size(), ~0ull);
    for (uint32_t layer : changed)
        (*shown)[layer] = sigs[layer];
    auto job = std::make_shared<std::optional<rust::Box<wy::Thumbnails>>>(
        m_editor->thumbnails(rust::Slice<const uint32_t>(changed.data(), changed.size())));
    const quint64 document = m_editorGeneration;
    QPointer<DocCanvas> self(this);
    // On Qt's global pool, which the application waits for when it quits,
    // so a job still running then can't touch destroyed statics.
    QThreadPool::globalInstance()->start([self, job, shown, document] {
        // 2x the panel's 70 × 50 box, for Retina screens.
        constexpr int w = 140, h = 100;
        rust::Vec<wy::Thumb> thumbs = wy::render_thumbnails(std::move(**job), w, h);
        for (const wy::Thumb &t : thumbs) {
            QImage image(t.rgba.data(), w, h, w * 4, QImage::Format_RGBA8888);
            ThumbnailStore::instance().put(document, t.layer, image.copy());
        }
        std::vector<uint32_t> layers;
        for (const wy::Thumb &t : thumbs)
            layers.push_back(t.layer);
        QCoreApplication *app = QCoreApplication::instance();
        if (!app)
            return;
        QMetaObject::invokeMethod(app, [self, shown, document, layers] {
            if (!self)
                return;
            self->m_thumbBusy = false;
            if (document == self->m_editorGeneration) {
                self->m_thumbSigs = *shown;
                for (uint32_t layer : layers)
                    ++self->m_thumbRevs[int(layer)];
                ++self->m_thumbRevision;
                emit self->thumbnailsChanged();
            }
            if (self->m_thumbAgain || document != self->m_editorGeneration) {
                self->m_thumbAgain = false;
                self->updateThumbnails();
            }
        }, Qt::QueuedConnection);
    });
}

// ---- Documents --------------------------------------------------------------

void DocCanvas::setEditor(rust::Box<wy::Editor> editor, const QString &name)
{
    m_editor = std::move(editor);
    ++m_editorGeneration;
    ThumbnailStore::instance().keepOnly(m_editorGeneration);
    m_thumbSigs.clear();
    m_thumbRevs.clear();
    ++m_thumbRevision;
    emit thumbnailsChanged();
    m_thumbTimer->start();
    m_docView = Affine2::from(m_editor->saved_view());
    m_user = {};
    limitZoom(outputCentre());
    m_brushZoomFrom = zoom();
    m_drag = Drag::None;
    m_selection = {};
    m_moving = false;
    emit selectionChanged();
    m_modified = false;
    m_name = name;
    applyTool();
    QStringList notes;
    for (const auto &w : m_editor->editor_warnings())
        notes << str(w);
    setStatus(notes.join(QStringLiteral("; ")));
    emit savePathChanged();
    emit documentChanged();
    emit viewChanged();
    update();
}

void DocCanvas::newDocument()
{
    ++m_openRequest; // a file still opening no longer replaces this
    m_savePath = QUrl();
    setEditor(wy::new_editor(), QStringLiteral("Untitled"));
}

// Opens on a worker thread (decompressing and replaying a big drawing
// takes a second or two); the window stays responsive meanwhile and the
// document is swapped in when it's ready. Only the latest request counts.
void DocCanvas::open(const QUrl &url)
{
    const QString path = localPath(url);
    const QString name = QFileInfo(path).fileName();
    const quint64 request = ++m_openRequest;
    setStatus(QStringLiteral("Opening %1…").arg(name));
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
                result->error = error;
            }
        } catch (const rust::Error &e) {
            result->error = name + QStringLiteral(": ") + QString::fromUtf8(e.what());
        }
        QCoreApplication *app = QCoreApplication::instance();
        if (!app)
            return;
        QMetaObject::invokeMethod(app, [self, request, path, name, result] {
            if (!self || request != self->m_openRequest)
                return;
            if (!result->editor) {
                self->setStatus(QStringLiteral("Couldn't open: ") + result->error);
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
    const QString path = withSuffix(url, localPath(url), QLatin1String(".art"));
    QString error;
    if (!writeFile(path, m_editor->save_bytes(toXf(view())), &error)) {
        setStatus(QStringLiteral("Couldn't save: ") + error);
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

void DocCanvas::undo()
{
    finishSelection();
    if (m_editor->undo())
        edited();
}

void DocCanvas::redo()
{
    finishSelection();
    if (m_editor->redo())
        edited();
}

// ---- Layers and pins --------------------------------------------------------

QVariantList DocCanvas::layers() const
{
    const rust::Vec<wy::LayerInfo> infos = m_editor->layer_infos();
    const rust::Vec<uint32_t> order = m_editor->layer_order();
    QVariantList out;
    for (size_t k = order.size(); k-- > 0;) {
        const uint32_t *it = &order[k];
        if (*it >= infos.size())
            continue;
        const wy::LayerInfo &l = infos[*it];
        out << QVariantMap{{QStringLiteral("index"), int(l.index)},
                           {QStringLiteral("name"), str(l.name)},
                           {QStringLiteral("visible"), l.visible},
                           {QStringLiteral("opacity"), l.opacity}};
    }
    return out;
}

int DocCanvas::activeLayer() const { return int(m_editor->active_layer()); }

bool DocCanvas::activeLayerVisible() const
{
    const auto infos = m_editor->layer_infos();
    const uint32_t active = m_editor->active_layer();
    return std::any_of(infos.begin(), infos.end(), [&](const wy::LayerInfo &l) { return l.index == active && l.visible; });
}

void DocCanvas::setActiveLayer(int layer)
{
    if (layer < 0 || layer == activeLayer())
        return;
    m_editor->set_active_layer(uint32_t(layer));
    emit documentChanged();
}

void DocCanvas::addLayer()
{
    m_editor->add_layer();
    edited();
}

void DocCanvas::setLayerVisible(int layer, bool visible)
{
    m_editor->set_layer_visible(uint32_t(layer), visible);
    edited();
}

void DocCanvas::setLayerOpacity(int layer, qreal opacity)
{
    m_editor->set_layer_opacity(uint32_t(layer), float(opacity));
    edited();
}

void DocCanvas::renameLayer(int layer, const QString &name)
{
    m_editor->set_layer_name(uint32_t(layer), name.toStdString());
    edited();
}

void DocCanvas::moveActiveLayer(bool up)
{
    if (m_editor->move_layer(m_editor->active_layer(), up))
        edited();
}

void DocCanvas::deleteActiveLayer()
{
    if (m_editor->delete_active_layer())
        edited();
}

// Shown when a command needs the layer visible (Mischief refuses too).
static const QString kHiddenLayer =
    QStringLiteral("The selected layer is hidden; show it to do that");

// A status message that clears itself after a few seconds.
void DocCanvas::flashStatus(const QString &s)
{
    setStatus(s);
    QTimer::singleShot(3000, this, [this, s] {
        if (m_status == s)
            setStatus(QString());
    });
}

void DocCanvas::clearActiveLayer()
{
    if (m_editor->clear_active_layer())
        edited();
    else
        flashStatus(kHiddenLayer);
}

void DocCanvas::clearCanvas()
{
    finishSelection();
    if (m_editor->clear_canvas())
        edited();
}

void DocCanvas::flipLayer(bool horizontally)
{
    finishSelection();
    transformLayer(aboutCentre(horizontally ? Affine2{-1, 0, 0, 1, 0, 0} : Affine2{1, 0, 0, -1, 0, 0}), 1.0);
}

void DocCanvas::mergeActiveLayerDown()
{
    if (m_editor->merge_active_layer_down())
        edited();
    else
        flashStatus(kHiddenLayer);
}

QVariantList DocCanvas::pins() const
{
    QVariantList out;
    for (const wy::PinInfo &p : m_editor->pins())
        out << QVariantMap{{QStringLiteral("name"), str(p.name)}};
    return out;
}

// A pin stores the view relative to the window centre (inferred: Mischief's
// "Home" pin is the identity view offset by half its window size).
void DocCanvas::goToPin(int index)
{
    const rust::Vec<wy::PinInfo> pins = m_editor->pins();
    if (index < 0 || size_t(index) >= pins.size())
        return;
    const QPointF c = outputCentre();
    setView(Affine2::translate(c.x(), c.y()) * Affine2::from(pins[size_t(index)].matrix));
}

void DocCanvas::addPin()
{
    const QPointF c = outputCentre();
    const QString name = QStringLiteral("Pin %1").arg(m_editor->pins().size() + 1);
    if (m_editor->add_pin(name.toStdString(), toXf(Affine2::translate(-c.x(), -c.y()) * view())))
        edited();
    else
        setStatus(QStringLiteral("This file's format (Mischief 2.0) can't store pins"));
}

void DocCanvas::removePin(int index)
{
    m_editor->remove_pin(size_t(std::max(index, 0)));
    edited();
}

// ---- Tool -------------------------------------------------------------------

void DocCanvas::setTool(const QVariantMap &tool)
{
    for (auto it = tool.begin(); it != tool.end(); ++it)
        m_tool.insert(it.key(), it.value());
    applyTool();
    emit toolChanged();
}

void DocCanvas::applyTool()
{
    const QColor c = m_tool.value(QStringLiteral("color")).value<QColor>();
    wy::ToolSettings t{};
    t.kind = uint32_t(std::clamp(m_tool.value(QStringLiteral("kind")).toInt(), 0, 2));
    t.r = uint8_t(c.red());
    t.g = uint8_t(c.green());
    t.b = uint8_t(c.blue());
    const auto [size, sensitivity] =
        scaledPen(std::clamp(m_tool.value(QStringLiteral("size")).toDouble(), 0.5, 1000.0),
                  std::clamp(m_tool.value(QStringLiteral("sizeMin")).toDouble(), 0.0, 1.0));
    t.size = float(size);
    t.size_min = float(sensitivity);
    t.opacity = float(std::clamp(m_tool.value(QStringLiteral("opacity")).toDouble(), 0.0, 1.0));
    t.opacity_min = float(std::clamp(m_tool.value(QStringLiteral("opacityMin")).toDouble(), 0.0, 1.0));
    t.noise = float(std::clamp(m_tool.value(QStringLiteral("noise")).toDouble(), 0.0, 1.0));
    t.eraser = m_tool.value(QStringLiteral("eraser")).toBool();
    m_editor->set_tool(t);
    // A new editor (New, Open) starts with the default smoothing.
    static constexpr uint32_t passes[] = {4, 8, 16, 24};
    m_editor->set_smoothing(passes[m_smoothing]);
    updateCursor();
}

// Mischief's BrushPresets::getBrush with zoom scaling on: both sizes
// (the largest, and the smallest under light pressure) are multiplied by
// the zoom, the largest kept within 2–128 and the smallest at most 128.
std::pair<double, double> DocCanvas::scaledPen(double size, double sensitivity) const
{
    if (!m_scaleBrush)
        return {size, sensitivity};
    const double z = m_brushZoomFrom > 0 ? zoom() / m_brushZoomFrom : 1.0;
    const double largest = std::clamp(size * z, 2.0, 128.0);
    const double smallest = std::min(size * (1 - sensitivity) * z, 128.0);
    return {largest, std::clamp((largest - smallest) / largest, 0.0, 1.0)};
}

void DocCanvas::setCursorStyle(int style)
{
    style = std::clamp(style, 0, 3);
    if (style == m_cursorStyle)
        return;
    m_cursorStyle = style;
    updateCursor();
    emit preferencesChanged();
}

void DocCanvas::setSmoothing(int level)
{
    level = std::clamp(level, 0, 3);
    if (level == m_smoothing)
        return;
    m_smoothing = level;
    applyTool();
    emit preferencesChanged();
}

void DocCanvas::setScaleBrushWithZoom(bool on)
{
    if (on == m_scaleBrush)
        return;
    m_scaleBrush = on;
    m_brushZoomFrom = zoom();
    applyTool();
    emit preferencesChanged();
}

// The cursor over the canvas: the preference while drawing (brush, eraser
// and shapes, as Mischief's _appSetToolCursor), otherwise the arrow.
void DocCanvas::updateCursor()
{
    const bool drawing = m_mode == 0 || m_mode == 8;
    const int style = drawing ? m_cursorStyle : 3;
    if (style != 0)
        m_cursorSize = -1;
    switch (style) {
    case 1:
        setCursor(Qt::CrossCursor);
        return;
    case 2:
        setCursor(Qt::BlankCursor);
        return;
    case 3:
        unsetCursor();
        return;
    }
    // A circle the pen's size: white under black, so it shows on any colour.
    const double size = scaledPen(std::clamp(m_tool.value(QStringLiteral("size")).toDouble(), 0.5, 1000.0), 0).first;
    const double d = std::clamp(size, 3.0, 400.0);
    if (d == m_cursorSize)
        return;
    m_cursorSize = d;
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : qApp->devicePixelRatio();
    const int side = int(std::ceil(d + 4 * dpr)) | 1;
    QImage img(side, side, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    {
        QPainter p(&img);
        p.setRenderHint(QPainter::Antialiasing);
        p.setBrush(Qt::NoBrush);
        const QPointF centre(side / 2.0, side / 2.0);
        p.setPen(QPen(QColor(255, 255, 255, 200), 3 * dpr));
        p.drawEllipse(centre, d / 2, d / 2);
        p.setPen(QPen(QColor(0, 0, 0, 230), dpr));
        p.drawEllipse(centre, d / 2, d / 2);
    }
    QPixmap pixmap = QPixmap::fromImage(img);
    pixmap.setDevicePixelRatio(dpr);
    setCursor(QCursor(pixmap));
}

void DocCanvas::setMode(int mode)
{
    if (mode == m_mode)
        return;
    finishPolyline(true);
    finishSelection();
    m_mode = mode;
    emit modeChanged();
}

// ---- View -------------------------------------------------------------------

QPointF DocCanvas::toOutput(QPointF p) const
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    return {p.x() * dpr, (height() - p.y()) * dpr};
}

QPointF DocCanvas::outputCentre() const
{
    return toOutput({width() / 2, height() / 2});
}

void DocCanvas::setView(const Affine2 &v)
{
    m_user = v * m_docView.inverse();
    limitZoom(outputCentre());
    emit viewChanged();
    update();
}

// Mischief's Reset Canvas View: the plain view (no zoom, rotation or
// pan; _gfxResetCanvasXform), not the view the drawing was saved with.
QString DocCanvas::fileLabel(const QUrl &url) const
{
    return QFileInfo(localPath(url)).fileName();
}

void DocCanvas::resetView()
{
    m_user = m_docView.inverse();
    emit viewChanged();
    update();
}

Affine2 DocCanvas::aboutCentre(const Affine2 &xf) const
{
    const QPointF c = outputCentre();
    return Affine2::translate(c.x(), c.y()) * xf * Affine2::translate(-c.x(), -c.y());
}

// Like Mischief, these first finish a selection being moved (its box is in
// window pixels).
void DocCanvas::flipCanvas(bool horizontally)
{
    if (m_moving)
        finishSelection();
    setView(aboutCentre(horizontally ? Affine2{-1, 0, 0, 1, 0, 0} : Affine2{1, 0, 0, -1, 0, 0}) * view());
}

void DocCanvas::zoomStep(bool in)
{
    if (m_moving)
        finishSelection();
    setView(aboutCentre(Affine2::scale(in ? 1.5 : 2.0 / 3.0)) * view());
}

// Mischief's _appProcessShowScreenRectange: scales `r` (output pixels) to
// fit the window, without a margin, and centres it, keeping the view's
// rotation and flips. False if the view's scale ends up out of range
// (Mischief warns but keeps the view).
bool DocCanvas::fitOutputRect(const QRectF &r)
{
    if (m_moving)
        finishSelection();
    const QPointF size = toOutput({width(), 0});
    if (r.width() <= 0 && r.height() <= 0)
        return true;
    if (size.x() <= 0 || size.y() <= 0)
        return true;
    const double k = r.width() / size.x() <= r.height() / size.y() ? size.y() / r.height() : size.x() / r.width();
    const double total = view().uniformScale() * k;
    const QPointF c = outputCentre();
    setView(Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-r.center().x(), -r.center().y())
            * view());
    return total > 1e-9 && total < 50000;
}

void DocCanvas::viewAllStrokes()
{
    const wy::Rgba b = m_editor->content_bounds(toXf(view()));
    if (!fitOutputRect(QRectF(QPointF(b.r, b.g), QPointF(b.b, b.a))))
        flashStatus(QStringLiteral("Maximum zoom reached. Pan around to find strokes or choose a pin."));
}

void DocCanvas::viewAllPins()
{
    // A pin's place is the canvas point it centres in the window.
    // (QRectF::united skips empty rectangles, so the bounds are kept here.)
    double x0 = HUGE_VAL, y0 = HUGE_VAL, x1 = -HUGE_VAL, y1 = -HUGE_VAL;
    for (const wy::PinInfo &pin : m_editor->pins()) {
        const Affine2 toWindow = view() * Affine2::from(pin.matrix).inverse();
        x0 = std::min(x0, toWindow.tx), x1 = std::max(x1, toWindow.tx);
        y0 = std::min(y0, toWindow.ty), y1 = std::max(y1, toWindow.ty);
    }
    if (x0 <= x1 && !fitOutputRect(QRectF(QPointF(x0, y0), QPointF(x1, y1))))
        flashStatus(QStringLiteral("Maximum zoom reached. Pan around to find pins or choose a pin."));
}

void DocCanvas::zoomAt(QPointF itemPos, double factor)
{
    const QPointF c = toOutput(itemPos);
    m_user = Affine2::translate(c.x(), c.y()) * Affine2::scale(factor) * Affine2::translate(-c.x(), -c.y()) * m_user;
    limitZoom(c);
    emit viewChanged();
    update();
}

// Mischief's zoom range (it warns outside it when fitting a view). Strokes
// are stored through f32 pen transforms, so far beyond it they'd jitter.
static constexpr double kMinZoom = 1e-9, kMaxZoom = 50000;

void DocCanvas::limitZoom(QPointF about)
{
    const double s = view().uniformScale();
    if (!(s > 0) || !std::isfinite(s)) { // a broken saved view
        m_docView = {};
        m_user = {};
        return;
    }
    const double k = std::clamp(s, kMinZoom, kMaxZoom) / s;
    if (k != 1)
        m_user = Affine2::translate(about.x(), about.y()) * Affine2::scale(k) * Affine2::translate(-about.x(), -about.y()) * m_user;
}

void DocCanvas::panBy(QPointF d)
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    m_user = Affine2::translate(d.x() * dpr, -d.y() * dpr) * m_user;
    update();
}

// ---- Input ------------------------------------------------------------------

void DocCanvas::pointer(Phase phase, QPointF pos, qreal pressure, bool navigate)
{
    const float p = float(std::clamp(pressure, 0.0, 1.0));
    if (phase == Phase::Press) {
        emit pressed();
        m_dragStart = m_dragLast = pos;
        m_dragStartUser = m_user;
        m_layerTool = m_mode;
        // Space + drag: Mischief's continuous transforms
        // (_appProcessStartXformShortcut): pan, with Cmd/Ctrl zoom, with
        // Shift rotate; the active layer instead of the view when a layer
        // tool is chosen.
        const bool layerTool = m_mode >= 4 && m_mode <= 6;
        Drag space = Drag::Pan;
        if (m_spaceHeld) {
            const Qt::KeyboardModifiers mods = m_modifiers; // of this press
            const int kind = mods & Qt::ControlModifier ? 1 : mods & Qt::ShiftModifier ? 3 : 2; // zoom, rotate, pan
            space = kind == 1 ? Drag::Zoom : kind == 3 ? Drag::Rotate : Drag::Pan;
            if (layerTool) {
                space = Drag::Layer;
                m_layerTool = kind == 1 ? 4 : kind == 3 ? 6 : 5;
            }
        }
        m_drag = navigate                ? Drag::Pan
                 : m_spaceHeld           ? space
                 : m_mode == 1           ? Drag::Zoom
                 : m_mode == 2           ? Drag::Pan
                 : m_mode == 3           ? Drag::Rotate
                 : m_mode == 7           ? Drag::Pick
                 : m_mode == 8           ? Drag::Shape
                 : m_mode == 9           ? Drag::Select
                 : m_mode >= 4           ? Drag::Layer
                                         : Drag::Draw;
        if (m_drag == Drag::Pick) {
            pick(pos);
            return;
        }
        if (m_drag == Drag::Shape) {
            shapePointer(phase, pos, p);
            return;
        }
        if (m_drag == Drag::Select) {
            selectPointer(phase, pos);
            return;
        }
        if (m_drag == Drag::Layer) {
            if (!activeLayerVisible()) { // Mischief refuses too
                flashStatus(kHiddenLayer);
                m_drag = Drag::None;
                return;
            }
            m_layerPreview = {};
        }
        if (m_drag == Drag::Draw) {
            const QPointF o = toOutput(pos);
            m_editor->begin_stroke(toXf(view()), float(o.x()), float(o.y()), p);
            update();
        }
        return;
    }
    switch (m_drag) {
    case Drag::None:
        return;
    case Drag::Draw: {
        const QPointF o = toOutput(pos);
        m_editor->add_sample(float(o.x()), float(o.y()), p);
        if (phase == Phase::Release) {
            m_editor->end_stroke();
            edited();
        }
        update();
        break;
    }
    case Drag::Pan:
        panBy(pos - m_dragLast);
        break;
    case Drag::Zoom: {
        // Drag up to zoom in around where the drag started.
        const QPointF c = toOutput(m_dragStart);
        const double k = std::pow(1.01, m_dragStart.y() - pos.y());
        m_user = Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-c.x(), -c.y())
                 * m_dragStartUser;
        limitZoom(c);
        emit viewChanged();
        update();
        break;
    }
    case Drag::Pick:
        pick(pos);
        break;
    case Drag::Shape:
        shapePointer(phase, pos, p);
        break;
    case Drag::Select:
    case Drag::Selection:
        selectPointer(phase, pos);
        break;
    case Drag::Layer: {
        double zoomScale = 1;
        m_layerPreview = layerDrag(pos, &zoomScale);
        if (phase == Phase::Release) {
            m_drag = Drag::None; // the preview ends as the transform lands
            transformLayer(m_layerPreview, zoomScale);
            m_layerPreview = {};
        }
        update();
        break;
    }
    case Drag::Rotate: {
        // Rotate around the canvas centre by the angle swept by the pointer.
        const QPointF c = outputCentre(), a = toOutput(m_dragStart) - c, b = toOutput(pos) - c;
        const double angle = std::atan2(b.y(), b.x()) - std::atan2(a.y(), a.x());
        m_user = Affine2::translate(c.x(), c.y()) * Affine2::rotate(angle) * Affine2::translate(-c.x(), -c.y())
                 * m_dragStartUser;
        update();
        break;
    }
    }
    m_dragLast = pos;
    if (phase == Phase::Release)
        m_drag = Drag::None;
}

// ---- Shapes -----------------------------------------------------------------

void DocCanvas::setShapeKind(int kind)
{
    if (kind == m_shapeKind)
        return;
    finishPolyline(true);
    m_shapeKind = kind;
    emit shapeKindChanged();
}

// The shape from the press to `to` (or the polyline so far), in the
// bridge's terms: rectangles corner to corner, ellipses from the centre,
// both square with Shift (Mischief's rules).
std::pair<uint8_t, std::vector<float>> DocCanvas::shapeNow(QPointF to, float pressure) const
{
    const QPointF o = toOutput(to), a = m_shapeAnchor;
    double dx = a.x() - o.x(), dy = a.y() - o.y();
    if (m_modifiers & Qt::ShiftModifier) {
        const double m = std::max(std::abs(dx), std::abs(dy));
        dx = std::copysign(m, dx);
        dy = std::copysign(m, dy);
    }
    switch (m_shapeKind) {
    case 0:
        return {0, {float(a.x()), float(a.y()), pressure, float(o.x()), float(o.y()), pressure}};
    case 1:
        return {3, {float(a.x() - dx / 2), float(a.y() - dy / 2), float(std::abs(dx)), float(std::abs(dy))}};
    case 2:
        return {4, {float(a.x()), float(a.y()), float(2 * std::abs(dx)), float(2 * std::abs(dy))}};
    default:
        return {uint8_t(m_shapeKind == 4 ? 2 : 1), m_polyPoints};
    }
}

void DocCanvas::shapePointer(Phase phase, QPointF pos, float pressure)
{
    const QPointF o = toOutput(pos);
    const bool poly = m_shapeKind >= 3;
    if (phase == Phase::Press) {
        if (poly) {
            const qint64 now = QDateTime::currentMSecsSinceEpoch();
            const QPointF d = o - m_lastPolyClickPos;
            const bool doubleClick = !m_polyPoints.empty() && now - m_lastPolyClick < 400 && QPointF::dotProduct(d, d) < 100;
            m_lastPolyClick = now;
            m_lastPolyClickPos = o;
            if (doubleClick) {
                m_drag = Drag::None;
                finishPolyline(true);
                return;
            }
            // Each press adds a point; dragging moves it until release.
            m_polyPoints.insert(m_polyPoints.end(), {float(o.x()), float(o.y()), pressure});
        } else {
            m_shapeAnchor = o;
        }
    } else if (poly && m_polyPoints.size() >= 3) {
        const size_t n = m_polyPoints.size();
        m_polyPoints[n - 3] = float(o.x());
        m_polyPoints[n - 2] = float(o.y());
        m_polyPoints[n - 1] = pressure;
    }
    const auto [kind, values] = shapeNow(pos, pressure);
    const rust::Slice<const float> v(values.data(), values.size());
    if (phase == Phase::Release && !poly) {
        const QPointF d = o - m_shapeAnchor;
        if (QPointF::dotProduct(d, d) >= 1) {
            m_editor->add_shape(toXf(view()), kind, v);
            edited();
        } else {
            m_editor->clear_live_shape();
        }
    } else {
        m_editor->set_live_shape(toXf(view()), kind, v);
    }
    update();
}

// Ends a polyline or polygon: adds it (if it has two points) or drops it.
void DocCanvas::finishPolyline(bool keep)
{
    if (m_polyPoints.empty())
        return;
    // Drop the point following the pen if it repeats the last click.
    std::vector<float> &p = m_polyPoints;
    while (p.size() >= 6 && p[p.size() - 3] == p[p.size() - 6] && p[p.size() - 2] == p[p.size() - 5])
        p.resize(p.size() - 3);
    if (keep && p.size() >= 6) {
        m_editor->add_shape(toXf(view()), uint8_t(m_shapeKind == 4 ? 2 : 1), rust::Slice<const float>(p.data(), p.size()));
        edited();
    } else {
        m_editor->clear_live_shape();
    }
    p.clear();
    update();
}

// ---- Selections ---------------------------------------------------------------

namespace {
QPointF rotated(QPointF p, double angle)
{
    const double c = std::cos(angle), s = std::sin(angle);
    return {c * p.x() - s * p.y(), s * p.x() + c * p.y()};
}
wy::Rgba rectOf(const QRectF &r)
{
    return {float(r.x()), float(r.y()), float(r.width()), float(r.height())};
}
const QString kNothingSelected = QStringLiteral("Nothing on this layer is in the selection");
} // namespace

std::array<QPointF, 4> DocCanvas::boxCorners(const Box &b) const
{
    const double w = b.size.width() / 2, h = b.size.height() / 2;
    std::array<QPointF, 4> out;
    const QPointF signs[4] = {{-1, -1}, {1, -1}, {1, 1}, {-1, 1}};
    for (int i = 0; i < 4; ++i)
        out[i] = b.centre + rotated({signs[i].x() * w, signs[i].y() * h}, b.angle);
    return out;
}

QVariantList DocCanvas::selection() const
{
    if (!m_moving && m_selection.isEmpty())
        return {};
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    const Box b = m_moving ? m_box : Box{m_selection.center(), m_selection.size(), 0};
    QVariantList out;
    for (QPointF p : boxCorners(b))
        out << QPointF(p.x() / dpr, height() - p.y() / dpr);
    return out;
}

bool DocCanvas::canPaste() const
{
    return m_editor->clipboard_width() > 0;
}

void DocCanvas::setSelectionRect(const QRectF &r)
{
    m_selection = r;
    emit selectionChanged();
    update();
}

// What a press at `o` (output pixels) does to the selection: corners scale
// it, just outside them rotates it, inside moves it.
DocCanvas::Handle DocCanvas::handleAt(QPointF o, QPointF *corner) const
{
    if (!m_moving && m_selection.isEmpty())
        return Handle::Outside;
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    const Box b = m_moving ? m_box : Box{m_selection.center(), m_selection.size(), 0};
    const QPointF local = rotated(o - b.centre, -b.angle);
    const double w = b.size.width() / 2, h = b.size.height() / 2;
    const double grab = 8 * dpr, turn = 28 * dpr;
    for (QPointF sign : {QPointF(-1, -1), QPointF(1, -1), QPointF(1, 1), QPointF(-1, 1)}) {
        const QPointF d = local - QPointF(sign.x() * w, sign.y() * h);
        const double dist = std::hypot(d.x(), d.y());
        const bool outside = std::abs(local.x()) > w || std::abs(local.y()) > h;
        // Images are placed by moving and scaling only (Mischief stores an
        // angle for them, but its units aren't known).
        if (dist <= grab || (outside && dist <= turn && !m_placing)) {
            *corner = sign;
            return dist <= grab ? Handle::Scale : Handle::Rotate;
        }
    }
    if (std::abs(local.x()) <= w && std::abs(local.y()) <= h)
        return Handle::Move;
    return Handle::Outside;
}

void DocCanvas::selectPointer(Phase phase, QPointF pos)
{
    const QPointF o = toOutput(pos);
    if (phase == Phase::Press) {
        QPointF corner;
        const Handle h = handleAt(o, &corner);
        if (h == Handle::Outside && m_placing) { // done placing the image
            finishSelection();
            m_drag = Drag::None;
            return;
        }
        if (h == Handle::Outside) { // a new selection
            finishSelection();
            m_drag = Drag::Select;
            setSelectionRect({});
            return;
        }
        if (!m_moving && !beginSelectionTransform()) {
            m_drag = Drag::None;
            return;
        }
        m_drag = Drag::Selection;
        m_handle = h;
        m_handleCorner = corner;
        m_boxAtPress = m_box;
        return;
    }
    if (m_drag == Drag::Select) {
        const QPointF a = toOutput(m_dragStart);
        double dx = o.x() - a.x(), dy = o.y() - a.y();
        if (m_modifiers & Qt::ShiftModifier) { // square, as Mischief does
            const double m = std::max(std::abs(dx), std::abs(dy));
            dx = std::copysign(m, dx);
            dy = std::copysign(m, dy);
        }
        QRectF r = QRectF(a, QSizeF(dx, dy)).normalized();
        if (phase == Phase::Release && (r.width() < 1 || r.height() < 1))
            r = {};
        setSelectionRect(r);
        return;
    }
    // Moving, scaling or rotating the selection.
    const Box &b0 = m_boxAtPress;
    Box b = b0;
    const QPointF from = toOutput(m_dragStart);
    switch (m_handle) {
    case Handle::Move:
        b.centre = b0.centre + (o - from);
        break;
    case Handle::Scale: {
        // The dragged corner follows the pointer; the box stays centred.
        const QPointF local = rotated(o - b0.centre, -b0.angle);
        double w = std::max(2 * std::abs(local.x()), 1.0), h = std::max(2 * std::abs(local.y()), 1.0);
        if (m_modifiers & Qt::ShiftModifier) {
            const double k = std::max(w / b0.size.width(), h / b0.size.height());
            w = b0.size.width() * k;
            h = b0.size.height() * k;
        }
        b.size = QSizeF(w, h);
        break;
    }
    case Handle::Rotate: {
        const QPointF u = from - b0.centre, v = o - b0.centre;
        b.angle = b0.angle + std::atan2(v.y(), v.x()) - std::atan2(u.y(), u.x());
        break;
    }
    case Handle::Outside:
        break;
    }
    m_box = b;
    // Where it was → where it is: about the original centre, scaled, turned
    // and moved (Mischief's selection transform).
    const double sx = b.size.width() / m_box0.size.width(), sy = b.size.height() / m_box0.size.height();
    const Affine2 xf = Affine2::translate(b.centre.x(), b.centre.y()) * Affine2::rotate(b.angle)
                       * Affine2{sx, 0, 0, sy, 0, 0} * Affine2::translate(-m_box0.centre.x(), -m_box0.centre.y());
    if (m_placing)
        m_editor->place_image(float(b.centre.x()), float(b.centre.y()), float(b.size.width()), float(b.size.height()));
    else
        m_editor->set_selection_transform(toXf(xf), float((sx + sy) / 2));
    emit selectionChanged();
    if (phase == Phase::Release)
        edited();
    update();
}

// Lifts what's in the selection so it can be moved, scaled and rotated.
bool DocCanvas::beginSelectionTransform()
{
    if (!m_editor->begin_selection_transform(toXf(view()), rectOf(m_selection))) {
        flashStatus(activeLayerVisible() ? kNothingSelected : kHiddenLayer);
        return false;
    }
    m_moving = true;
    m_box0 = m_box = Box{m_selection.center(), m_selection.size(), 0};
    emit selectionChanged();
    emit documentChanged();
    return true;
}

void DocCanvas::transformSelection()
{
    if (m_moving || m_selection.isEmpty())
        return;
    if (beginSelectionTransform())
        update();
}

void DocCanvas::finishSelection()
{
    if (m_moving) {
        m_moving = false;
        if (m_placing) {
            m_placing = false;
            m_editor->finish_placing();
            if (m_mode != m_modeBeforePlacing) { // back to the tool before
                m_mode = m_modeBeforePlacing;
                emit modeChanged();
            }
        } else {
            m_editor->end_selection_transform();
        }
        edited();
    }
    if (m_drag == Drag::Selection || m_drag == Drag::Select)
        m_drag = Drag::None;
    m_selection = {};
    emit selectionChanged();
}

void DocCanvas::cutSelection()
{
    if (m_moving) {
        flashStatus(QStringLiteral("Finish moving the selection first"));
        return;
    }
    if (m_selection.isEmpty())
        return;
    if (!m_editor->cut_selection(toXf(view()), rectOf(m_selection))) {
        flashStatus(activeLayerVisible() ? kNothingSelected : kHiddenLayer);
        return;
    }
    finishSelection();
    edited();
}

void DocCanvas::copySelection()
{
    if (m_moving) {
        flashStatus(QStringLiteral("Finish moving the selection first"));
        return;
    }
    if (m_selection.isEmpty())
        return;
    if (!m_editor->copy_selection(toXf(view()), rectOf(m_selection))) {
        flashStatus(activeLayerVisible() ? kNothingSelected : kHiddenLayer);
        return;
    }
    finishSelection();
}

void DocCanvas::pasteSelection()
{
    finishSelection();
    const float w = m_editor->clipboard_width(), h = m_editor->clipboard_height();
    if (w <= 0) {
        flashStatus(QStringLiteral("Nothing to paste"));
        return;
    }
    // Centred in the window, like Mischief, on a new layer, with the
    // layer move tool to place it.
    const QPointF size = toOutput(QPointF(width(), 0));
    if (m_editor->paste(toXf(view()), float((size.x() - w) / 2), float((size.y() - h) / 2))) {
        edited();
        setMode(5);
    }
}

void DocCanvas::deselect()
{
    finishSelection();
}

// Reads the colour under `pos` from the next frame (see colorPicked).
void DocCanvas::pick(QPointF pos)
{
    const QPointF o = toOutput(pos);
    m_pickAt = QPoint(int(std::floor(o.x())), int(std::floor(o.y())));
    m_pickPending = true;
    update();
}

// Like the view tools, but for the active layer and pivoting on the centre
// of the window, as Mischief's layer tools do: drag up to scale, drag to
// move, sweep around the centre to rotate.
Affine2 DocCanvas::layerDrag(QPointF pos, double *zoomScale) const
{
    const QPointF c = outputCentre(), a = toOutput(m_dragStart), b = toOutput(pos);
    switch (m_layerTool) {
    case 4: {
        const double k = std::pow(1.01, m_dragStart.y() - pos.y());
        *zoomScale = k;
        return Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-c.x(), -c.y());
    }
    case 5:
        return Affine2::translate(b.x() - a.x(), b.y() - a.y());
    default: {
        const QPointF u = a - c, v = b - c;
        const double angle = std::atan2(v.y(), v.x()) - std::atan2(u.y(), u.x());
        return Affine2::translate(c.x(), c.y()) * Affine2::rotate(angle) * Affine2::translate(-c.x(), -c.y());
    }
    }
}

void DocCanvas::transformLayer(const Affine2 &xf, double zoomScale)
{
    if (xf == Affine2{})
        return; // a click without a drag
    if (m_editor->transform_active_layer(toXf(view()), toXf(xf), float(zoomScale)))
        edited();
    else
        flashStatus(kHiddenLayer);
}

void DocCanvas::itemChange(ItemChange change, const ItemChangeData &value)
{
    // Qt Quick gives tablet events to pointer handlers, not items, so take
    // them at the window (see apps/pen-spike/README.md).
    if (change == ItemSceneChange) {
        if (m_filteredWindow)
            m_filteredWindow->removeEventFilter(this);
        m_filteredWindow = value.window;
        if (value.window)
            value.window->installEventFilter(this);
    }
    QQuickRhiItem::itemChange(change, value);
}

bool DocCanvas::eventFilter(QObject *watched, QEvent *e)
{
    switch (e->type()) {
    case QEvent::TabletPress:
    case QEvent::TabletMove:
    case QEvent::TabletRelease:
        if (handleWindowTablet(static_cast<QTabletEvent *>(e)))
            return true;
        break;
    default:
        break;
    }
    return QQuickRhiItem::eventFilter(watched, e);
}

bool DocCanvas::handleWindowTablet(QTabletEvent *e)
{
    const QPointF local = mapFromScene(e->position());
    m_modifiers = e->modifiers();
    if (e->type() == QEvent::TabletPress) {
        // Leave presses on panels (items marked `blocksPen`) to them.
        if (!contains(local))
            return false;
        // Leave them to an open popup (a menu or dialog) too: they live in
        // Qt Quick Controls' overlay, a child of the window's root item. A
        // press outside a menu then just closes it. Tooltips are in the
        // overlay too but don't count: on touch screens a button's tooltip
        // can stay up after a tap, and the pen's next press would go to it
        // (and on to the canvas as a mouse press, without pressure).
        if (QQuickWindow *w = window()) {
            for (QQuickItem *overlay : w->contentItem()->childItems()) {
                if (!overlay->isVisible() || !overlay->inherits("QQuickOverlay"))
                    continue;
                for (QQuickItem *item : overlay->childItems()) {
                    // A popup's item has the popup as its QObject parent.
                    if (item->isVisible() && !(item->parent() && item->parent()->inherits("QQuickToolTip")))
                        return false;
                }
            }
        }
        for (QQuickItem *item = window() ? window()->contentItem() : nullptr; item;) {
            if (item != this && item->property("blocksPen").toBool())
                return false;
            const QPointF p = item->mapFromScene(e->position());
            item = item->childAt(p.x(), p.y());
        }
        m_tabletStroke = true;
        pointer(Phase::Press, local, e->pressure());
    } else if (!m_tabletStroke) {
        return false;
    } else if (e->type() == QEvent::TabletRelease) {
        m_tabletStroke = false;
        pointer(Phase::Release, local, e->pressure());
    } else {
        pointer(Phase::Move, local, e->pressure());
    }
    e->accept();
    return true;
}

bool DocCanvas::event(QEvent *e)
{
    if (e->type() == QEvent::NativeGesture) {
        auto *g = static_cast<QNativeGestureEvent *>(e);
        if (g->gestureType() == Qt::ZoomNativeGesture) {
            zoomAt(g->position(), 1.0 + g->value());
            return true;
        }
    }
    return QQuickRhiItem::event(e);
}

void DocCanvas::wheelEvent(QWheelEvent *e)
{
    if (e->modifiers() & (Qt::ControlModifier | Qt::MetaModifier)) {
        zoomAt(e->position(), std::pow(1.0015, e->angleDelta().y()));
    } else {
        // Trackpads give pixel deltas; mouse wheels only angle deltas.
        panBy(e->pixelDelta().isNull() ? QPointF(e->angleDelta()) / 2.0 : QPointF(e->pixelDelta()));
    }
    e->accept();
}

namespace {
// Pen input that arrives as mouse events: real pressure from macOS.
qreal mousePressure(const QMouseEvent *e)
{
    MacPenSample native;
    return macPenLookup(e->timestamp(), &native) ? native.pressure : 1.0;
}
} // namespace

void DocCanvas::mousePressEvent(QMouseEvent *e)
{
    m_modifiers = e->modifiers();
    forceActiveFocus();
    pointer(Phase::Press, e->position(), mousePressure(e), e->button() == Qt::MiddleButton);
    e->accept();
}

void DocCanvas::mouseMoveEvent(QMouseEvent *e)
{
    m_modifiers = e->modifiers();
    pointer(Phase::Move, e->position(), mousePressure(e));
}

void DocCanvas::mouseReleaseEvent(QMouseEvent *e)
{
    m_modifiers = e->modifiers();
    pointer(Phase::Release, e->position(), mousePressure(e));
}

// One finger is the mouse (pressure 1). A second finger drops what the
// first started and the two pan, zoom and rotate: the canvas point under
// their centre stays under it, scaled by how far they've spread and, once
// they've turned past kTouchRotateThreshold, turned with them. Lifting one
// ends the gesture; nothing more happens until all are up. Touches during
// a pen stroke (a resting palm) are taken and ignored.
namespace {
// How far two fingers turn before the view rotates with them (radians).
constexpr double kTouchRotateThreshold = qDegreesToRadians(8.0);
} // namespace

void DocCanvas::touchEvent(QTouchEvent *e)
{
    e->accept();
    if (m_tabletStroke && m_touchId < 0 && !m_pinching)
        return;
    QList<const QEventPoint *> down;
    if (e->type() != QEvent::TouchEnd)
        for (const QEventPoint &p : e->points())
            if (p.state() != QEventPoint::Released)
                down.append(&p);

    if (down.size() >= 2) {
        if (m_touchId >= 0) {
            abandonDrag();
            m_touchId = -1;
        }
        const QPointF a = down[0]->position(), b = down[1]->position();
        const std::array<int, 2> ids{down[0]->id(), down[1]->id()};
        const double spread = std::max(QLineF(a, b).length(), 1.0);
        const QPointF d = toOutput(b) - toOutput(a); // y up, as the view's angles
        const double angle = std::atan2(d.y(), d.x());
        if (!m_pinching || ids != m_pinchIds) { // (re)start from here
            m_pinching = m_touchSpent = true;
            m_pinchIds = ids;
            m_pinchCentre0 = (a + b) / 2;
            m_pinchSpread0 = spread;
            m_pinchAngle0 = angle;
            m_pinchRotating = false;
            m_pinchUser0 = m_user;
            return;
        }
        // Rotation waits until the fingers have turned past a threshold, so
        // pinches and pans stay level, then follows from there (no jump).
        double turn = std::remainder(angle - m_pinchAngle0, 2 * M_PI);
        if (!m_pinchRotating && std::abs(turn) >= kTouchRotateThreshold) {
            m_pinchRotating = true;
            m_pinchAngle0 += std::copysign(kTouchRotateThreshold, turn);
            turn = std::remainder(angle - m_pinchAngle0, 2 * M_PI);
        }
        const QPointF c = toOutput((a + b) / 2), c0 = toOutput(m_pinchCentre0);
        m_user = Affine2::translate(c.x(), c.y()) * Affine2::rotate(m_pinchRotating ? turn : 0.0)
                 * Affine2::scale(spread / m_pinchSpread0) * Affine2::translate(-c0.x(), -c0.y()) * m_pinchUser0;
        limitZoom(c);
        emit viewChanged();
        update();
        return;
    }
    m_pinching = false;
    if (down.isEmpty() && m_touchSpent) {
        resetTouch();
        return;
    }
    if (m_touchSpent)
        return;
    for (const QEventPoint &p : e->points()) {
        m_modifiers = e->modifiers();
        if (m_touchId < 0 && p.state() == QEventPoint::Pressed) {
            m_touchId = p.id();
            forceActiveFocus();
            pointer(Phase::Press, p.position(), 1.0);
        } else if (p.id() == m_touchId) {
            const bool up = p.state() == QEventPoint::Released || e->type() == QEvent::TouchEnd;
            pointer(up ? Phase::Release : Phase::Move, p.position(), 1.0);
            if (up)
                m_touchId = -1;
        }
    }
}

// Touches taken away (the system claimed them, a popup opened).
void DocCanvas::touchUngrabEvent()
{
    if (m_touchId >= 0)
        abandonDrag();
    resetTouch();
}

void DocCanvas::resetTouch()
{
    m_touchId = -1;
    m_pinching = m_touchSpent = false;
    m_pinchIds = {-1, -1};
}

void DocCanvas::abandonDrag()
{
    switch (m_drag) {
    case Drag::Draw:
        m_editor->cancel_stroke();
        break;
    case Drag::Shape:
        if (m_shapeKind >= 3 && m_polyPoints.size() >= 3) // the point this press added
            m_polyPoints.resize(m_polyPoints.size() - 3);
        if (m_shapeKind >= 3 && !m_polyPoints.empty()) {
            const auto [kind, values] = shapeNow(m_dragLast, 1);
            m_editor->set_live_shape(toXf(view()), kind, rust::Slice<const float>(values.data(), values.size()));
        } else {
            m_editor->clear_live_shape();
        }
        break;
    case Drag::Layer:
        m_layerPreview = {};
        break;
    case Drag::Select:
    case Drag::Selection:
        selectPointer(Phase::Release, m_dragLast); // keeps what the drag got to
        break;
    default:
        break;
    }
    m_drag = Drag::None;
    update();
}

void DocCanvas::keyPressEvent(QKeyEvent *e)
{
    if (e->key() == Qt::Key_Space && !e->isAutoRepeat()) {
        m_spaceHeld = true;
        return;
    }
    if (m_mode == 9 && (m_moving || !m_selection.isEmpty())
        && (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter || e->key() == Qt::Key_Escape)) {
        finishSelection();
        return;
    }
    if (m_mode == 8 && !m_polyPoints.empty()) {
        if (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter) {
            finishPolyline(true);
            return;
        }
        if (e->key() == Qt::Key_Escape) {
            finishPolyline(false);
            return;
        }
    }
    // Arrow keys nudge the layer with the move tool, like Mischief: one
    // pixel on screen (ten with Shift), each its own undo step.
    if (m_mode == 5 && m_drag == Drag::None) {
        const double step = e->modifiers() & Qt::ShiftModifier ? 10 : 1;
        const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
        double dx = 0, dy = 0;
        switch (e->key()) {
        case Qt::Key_Left: dx = -step; break;
        case Qt::Key_Right: dx = step; break;
        case Qt::Key_Up: dy = step; break; // output y is up
        case Qt::Key_Down: dy = -step; break;
        default: break;
        }
        if (dx != 0 || dy != 0) {
            transformLayer(Affine2::translate(dx * dpr, dy * dpr), 1);
            return;
        }
    }
    QQuickRhiItem::keyPressEvent(e);
}

void DocCanvas::keyReleaseEvent(QKeyEvent *e)
{
    if (e->key() == Qt::Key_Space && !e->isAutoRepeat()) {
        m_spaceHeld = false;
        return;
    }
    QQuickRhiItem::keyReleaseEvent(e);
}

bool DocCanvas::saveSelectionAs(const QUrl &url)
{
    if (m_selection.isEmpty() || m_moving)
        return false;
    const QString path = withSuffix(url, localPath(url), QLatin1String(".art"));
    const rust::Vec<uint8_t> bytes = m_editor->selection_bytes(toXf(view()), rectOf(m_selection));
    if (bytes.empty()) {
        flashStatus(QStringLiteral("Nothing is in the selection"));
        return false;
    }
    QString error;
    if (!writeFile(path, bytes, &error)) {
        setStatus(QStringLiteral("Couldn't save: ") + error);
        return false;
    }
    emit fileUsed(fileUrl(path));
    // Mischief: "Saving selection does not save pins. Sorry."
    if (!m_editor->pins().empty())
        flashStatus(QStringLiteral("Saved without pins: they aren't saved with a selection"));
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
        setStatus(QStringLiteral("Couldn't export: ") + error);
        return false;
    }
    // Quality 95 for JPEG; PNG keeps Qt's default compression (its
    // "quality" is the inverse of compression). The paper is opaque, so
    // JPEG's lack of alpha doesn't matter.
    if (!img.save(path, jpeg ? "JPEG" : "PNG", jpeg ? 95 : -1)) {
        setStatus(QStringLiteral("Couldn't write ") + path);
        return false;
    }
    flashStatus(QStringLiteral("Exported %1").arg(QFileInfo(path).fileName()));
    return true;
}

void DocCanvas::importImage(const QUrl &url)
{
    const QString path = localPath(url);
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly)) {
        setStatus(QStringLiteral("Couldn't open ") + QFileInfo(path).fileName());
        return;
    }
    if (file.size() > 140000000) { // Mischief's limit
        flashStatus(QStringLiteral("The image file is too large!"));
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
        flashStatus(QString::fromUtf8(e.what()));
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
