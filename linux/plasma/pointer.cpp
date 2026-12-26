// SPDX-License-Identifier: GPL-3.0-only
// The folder view sits above the wallpaper in Plasma. A MouseArea below it cannot see
// presses; one above it breaks desktop icons. Observe only this desktop's window instead.
#include <QMouseEvent>
#include <QQmlExtensionPlugin>
#include <QQuickWindow>
#include <QPointer>
#include <QWaylandCompositor>
#include <QWaylandQuickItem>
#include <QWaylandSeat>

class WallpaperPointer : public QQuickItem {
    Q_OBJECT
public:
    WallpaperPointer() {
        connect(this, &QQuickItem::windowChanged, this, [this](QQuickWindow *window) {
            if (m_window) m_window->removeEventFilter(this);
            m_window = window;
            if (window) window->installEventFilter(this);
        });
    }

protected:
    bool eventFilter(QObject *source, QEvent *event) override {
        const auto type = event->type();
        const bool leave = type == QEvent::Leave || type == QEvent::Hide
                         || type == QEvent::UngrabMouse;
        if (source != m_window || (!leave && type != QEvent::MouseMove
            && type != QEvent::MouseButtonPress && type != QEvent::MouseButtonDblClick
            && type != QEvent::MouseButtonRelease)) return false;
        auto *item = qobject_cast<QWaylandQuickItem *>(parentItem());
        if (!item || !item->compositor()) return false;
        auto *seat = item->compositor()->defaultSeat();
        if (!seat) return false;
        auto *view = item->view();
        if (leave || !item->isVisible() || !item->surface() || !item->surface()->hasContent()) {
            if (seat->mouseFocus() == view) {
                if (m_pressed) seat->sendMouseReleaseEvent(Qt::LeftButton);
                seat->setMouseFocus(nullptr);
            }
            m_pressed = false;
            return false;
        }
        auto *mouse = static_cast<QMouseEvent *>(event);
        if (type != QEvent::MouseMove && mouse->button() != Qt::LeftButton) return false;
        const auto pos = item->mapFromScene(mouse->position());
        if (!m_pressed && !item->contains(pos)) return false;
        const auto local = item->mapToSurface(pos);
        if (!m_pressed && !item->inputRegionContains(pos)) return false;
        seat->sendMouseMoveEvent(view, local, local);
        if (type == QEvent::MouseButtonRelease) {
            if (m_pressed) seat->sendMouseReleaseEvent(Qt::LeftButton);
            m_pressed = false;
        } else if (type != QEvent::MouseMove && !m_pressed) {
            seat->sendMousePressEvent(Qt::LeftButton);
            m_pressed = true;
        }
        return false; // Never filter Plasma's own mouse events or take keyboard focus.
    }
private:
    QPointer<QQuickWindow> m_window;
    bool m_pressed = false;
};

class WallpaperInputPlugin final : public QQmlExtensionPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QQmlExtensionInterface_iid)
public:
    void registerTypes(const char *uri) override {
        qmlRegisterType<WallpaperPointer>(uri, 1, 0, "WallpaperPointer");
    }
};
#include "pointer.moc"
