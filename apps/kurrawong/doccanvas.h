#pragma once

// The drawing canvas: owns the document editor (Rust), turns pen, mouse
// and trackpad input into strokes, pan and zoom, and hands snapshots of the
// scene to SceneRenderer on the render thread.
//
// Input: pen or left mouse button draws; middle button, or Space + drag,
// pans; two-finger scroll pans; pinch or Ctrl/Cmd + scroll zooms.

#include <QColor>
#include <QPointF>
#include <QPointer>
#include <QQuickRhiItem>
#include <QUrl>

#include "scenerenderer.h"

class QTabletEvent;

class DocCanvas : public QQuickRhiItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QString status READ status NOTIFY statusChanged)
    Q_PROPERTY(QUrl savePath READ savePath NOTIFY savePathChanged)
    Q_PROPERTY(bool canUndo READ canUndo NOTIFY documentChanged)
    Q_PROPERTY(bool modified READ modified NOTIFY documentChanged)
    // Pen for new strokes. brush: 0 marker, 1 pencil, 2 chisel.
    Q_PROPERTY(int brush READ brush WRITE setBrush NOTIFY toolChanged)
    Q_PROPERTY(bool eraser READ eraser WRITE setEraser NOTIFY toolChanged)
    Q_PROPERTY(qreal brushSize READ brushSize WRITE setBrushSize NOTIFY toolChanged)
    Q_PROPERTY(qreal brushOpacity READ brushOpacity WRITE setBrushOpacity NOTIFY toolChanged)
    Q_PROPERTY(QColor color READ color WRITE setColor NOTIFY toolChanged)

public:
    DocCanvas();
    ~DocCanvas() override;

    QString status() const { return m_status; }
    QUrl savePath() const { return m_savePath; }
    bool canUndo() const;
    bool modified() const { return m_modified; }

    int brush() const;
    void setBrush(int kind);
    bool eraser() const;
    void setEraser(bool on);
    qreal brushSize() const;
    void setBrushSize(qreal size);
    qreal brushOpacity() const;
    void setBrushOpacity(qreal opacity);
    QColor color() const;
    void setColor(const QColor &c);

    Q_INVOKABLE void newDocument();
    Q_INVOKABLE void open(const QUrl &url);
    // Saves to `url` and remembers it for later saves.
    Q_INVOKABLE bool saveAs(const QUrl &url);
    Q_INVOKABLE void undo();
    Q_INVOKABLE void resetView();

signals:
    void statusChanged();
    void savePathChanged();
    void documentChanged();
    void toolChanged();

protected:
    QQuickRhiItemRenderer *createRenderer() override;
    bool event(QEvent *e) override;
    bool eventFilter(QObject *watched, QEvent *e) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;
    void wheelEvent(QWheelEvent *e) override;
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;
    void mouseReleaseEvent(QMouseEvent *e) override;
    void keyPressEvent(QKeyEvent *e) override;
    void keyReleaseEvent(QKeyEvent *e) override;

private:
    friend class DocCanvasRenderer;
    enum class Phase { Press, Move, Release };

    Affine2 view() const { return m_user * m_docView; }
    QPointF toOutput(QPointF itemPos) const;
    void zoomAt(QPointF itemPos, double factor);
    void panBy(QPointF itemDelta);
    void setStatus(const QString &s);
    void setEditor(rust::Box<kw::Editor> editor, const QString &name);
    void penSample(Phase phase, QPointF itemPos, qreal pressure);
    bool handleWindowTablet(QTabletEvent *e);
    kw::ToolSettings tool() const;
    void setTool(const kw::ToolSettings &t);

    rust::Box<kw::Editor> m_editor;
    quint64 m_editorGeneration = 0; // changes with each new/opened document
    QString m_status;
    QUrl m_savePath;
    bool m_modified = false;
    Affine2 m_docView; // view saved in the document
    Affine2 m_user;    // pan/zoom on top of it

    bool m_drawing = false;
    bool m_tabletStroke = false;
    bool m_panning = false;
    bool m_spaceHeld = false;
    QPointF m_lastPan;
    QPointer<QObject> m_filteredWindow;
};
