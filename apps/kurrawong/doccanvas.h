#pragma once

// Canvas item showing a document, rendered by SceneRenderer. Starts at the
// view saved in the document; drag or scroll to pan, pinch or
// Ctrl/Cmd-scroll to zoom.

#include <QPointF>
#include <QQuickRhiItem>
#include <QUrl>

#include <optional>

#include "scenerenderer.h"

class DocCanvas : public QQuickRhiItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QUrl source READ source WRITE setSource NOTIFY sourceChanged)
    Q_PROPERTY(QString status READ status NOTIFY statusChanged)

public:
    DocCanvas();

    QUrl source() const { return m_source; }
    void setSource(const QUrl &url);
    QString status() const { return m_status; }

    Q_INVOKABLE void resetView();

signals:
    void sourceChanged();
    void statusChanged();

protected:
    QQuickRhiItemRenderer *createRenderer() override;
    bool event(QEvent *e) override;
    void wheelEvent(QWheelEvent *e) override;
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;

private:
    friend class DocCanvasRenderer;

    // Item coordinates → output pixels, y up.
    QPointF toOutput(QPointF itemPos) const;
    void zoomAt(QPointF itemPos, double factor);
    void setStatus(const QString &s);

    QUrl m_source;
    QString m_status;
    std::optional<rust::Box<kw::Scene>> m_pending; // handed to the renderer
    Affine2 m_docView;                             // saved view
    Affine2 m_user;                                // pan/zoom on top of it
    QPointF m_lastDrag;
};
