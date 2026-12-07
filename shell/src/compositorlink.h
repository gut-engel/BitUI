// The shell's view of the compositor: windows, focus, the notch, the theme.
//
// Everything here comes over `org.bitui.Compositor1` (see the compositor's
// `dbus` module). The shell holds no truth of its own about the desktop: if
// the compositor is not there, every property reads as empty and the bar
// still draws, which is what happens for a moment every time the shell is
// restarted on its own.
#pragma once

#include <QDBusInterface>
#include <QDBusMessage>
#include <QObject>
#include <QVariantList>
#include <QVariantMap>

namespace BitUI {

class CompositorLink : public QObject
{
    Q_OBJECT

    // Whether the compositor answered at all. The bar greys its window
    // controls out rather than pretending they would work.
    Q_PROPERTY(bool connected READ connected NOTIFY connectedChanged)
    // Every window, bottom to top, as maps: id, appId, title, pid, focused,
    // minimized, zoomed.
    Q_PROPERTY(QVariantList windows READ windows NOTIFY windowsChanged)
    Q_PROPERTY(QVariantMap focusedWindow READ focusedWindow NOTIFY focusedWindowChanged)
    // The window controls' notch. `notchDocked` says a zoomed window's notch
    // is in the bar's own strip right now, and the bar has to leave the first
    // `notchWidth` pixels of its left end clear for it.
    Q_PROPERTY(bool notchDocked READ notchDocked NOTIFY notchChanged)
    Q_PROPERTY(int notchX READ notchX NOTIFY notchChanged)
    Q_PROPERTY(int notchWidth READ notchWidth NOTIFY notchChanged)
    Q_PROPERTY(int notchHeight READ notchHeight NOTIFY notchChanged)
    // "light" or "dark", owned by the compositor so that its window controls
    // and the shell's bar can never disagree.
    Q_PROPERTY(QString theme READ theme WRITE setTheme NOTIFY themeChanged)

public:
    explicit CompositorLink(QObject *parent = nullptr);

    bool connected() const { return m_connected; }
    QVariantList windows() const { return m_windows; }
    QVariantMap focusedWindow() const { return m_focused; }
    bool notchDocked() const { return m_notchDocked; }
    int notchX() const { return m_notchX; }
    int notchWidth() const { return m_notchWidth; }
    int notchHeight() const { return m_notchHeight; }
    QString theme() const { return m_theme; }

    void setTheme(const QString &theme);

    // Raise and focus a window, as clicking its Dock icon does.
    Q_INVOKABLE void activateWindow(uint id);
    // One of "force-kill", "close", "minimize", "zoom", by the same path a
    // click on the control itself takes — confirmation dialog included.
    Q_INVOKABLE void activateControl(uint id, const QString &control);
    // End the BitUI session. The compositor does it, so that Log Out means
    // the same thing on a TTY and nested inside another desktop.
    Q_INVOKABLE void endSession();

signals:
    void connectedChanged();
    void windowsChanged();
    void focusedWindowChanged();
    void notchChanged();
    void themeChanged();

private slots:
    void onFocusChanged(const QDBusMessage &message);
    void onWindowAdded(const QDBusMessage &message);
    void onWindowRemoved(const QDBusMessage &message);
    void onWindowChanged(const QDBusMessage &message);
    void onNotchChanged(const QDBusMessage &message);
    void onThemeChanged(const QDBusMessage &message);
    void onOwnerChanged(const QString &service, const QString &was, const QString &now);

private:
    void connectSignals();
    void refreshAll();
    void refreshWindows();
    void refreshNotch();
    void refreshTheme();
    void setConnected(bool connected);
    void takeNotch(bool docked, int x, int width, int height);

    QDBusInterface *m_compositor = nullptr;
    bool m_connected = false;
    QVariantList m_windows;
    QVariantMap m_focused;
    bool m_notchDocked = false;
    int m_notchX = 0;
    int m_notchWidth = 0;
    int m_notchHeight = 0;
    QString m_theme = QStringLiteral("light");
};

} // namespace BitUI
