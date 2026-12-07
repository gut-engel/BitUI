#include "compositorlink.h"

#include <QDBusArgument>
#include <QDBusConnection>
#include <QDBusPendingCall>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QDBusServiceWatcher>
#include <QDebug>

namespace BitUI {

namespace {

constexpr auto SERVICE = "org.bitui.Compositor1";
constexpr auto PATH = "/org/bitui/Compositor1";
constexpr auto IFACE = "org.bitui.Compositor1";

// One `(ussubbb)` — the compositor's `WindowInfo` — as a map QML can read.
QVariantMap windowFromArgument(const QDBusArgument &argument)
{
    uint id = 0;
    QString appId;
    QString title;
    uint pid = 0;
    bool focused = false;
    bool minimized = false;
    bool zoomed = false;

    argument.beginStructure();
    argument >> id >> appId >> title >> pid >> focused >> minimized >> zoomed;
    argument.endStructure();

    return QVariantMap{
        {QStringLiteral("id"), id},
        {QStringLiteral("appId"), appId},
        {QStringLiteral("title"), title},
        {QStringLiteral("pid"), pid},
        {QStringLiteral("focused"), focused},
        {QStringLiteral("minimized"), minimized},
        {QStringLiteral("zoomed"), zoomed},
    };
}

// The first window of an `a(ussubbb)`, which is how the compositor says
// "the focused window, or nothing": D-Bus has no option type, and a
// sentinel id would be a trap for every caller that forgot it.
QVariantList windowsFromArgument(const QDBusArgument &argument)
{
    QVariantList windows;
    argument.beginArray();
    while (!argument.atEnd()) {
        windows.append(windowFromArgument(argument));
    }
    argument.endArray();
    return windows;
}

QVariant firstArgument(const QDBusMessage &message)
{
    const QList<QVariant> arguments = message.arguments();
    return arguments.isEmpty() ? QVariant() : arguments.first();
}

} // namespace

CompositorLink::CompositorLink(QObject *parent)
    : QObject(parent)
{
    m_compositor = new QDBusInterface(QString::fromLatin1(SERVICE),
                                      QString::fromLatin1(PATH),
                                      QString::fromLatin1(IFACE),
                                      QDBusConnection::sessionBus(),
                                      this);

    // The compositor may well outlive several shells, and a shell started by
    // the login manager may well be up before the compositor owns its name.
    // Either way the link repairs itself rather than needing a restart.
    auto *watcher = new QDBusServiceWatcher(QString::fromLatin1(SERVICE),
                                            QDBusConnection::sessionBus(),
                                            QDBusServiceWatcher::WatchForOwnerChange,
                                            this);
    connect(watcher, &QDBusServiceWatcher::serviceOwnerChanged,
            this, &CompositorLink::onOwnerChanged);

    connectSignals();
    refreshAll();
}

void CompositorLink::connectSignals()
{
    QDBusConnection bus = QDBusConnection::sessionBus();
    const auto service = QString::fromLatin1(SERVICE);
    const auto path = QString::fromLatin1(PATH);
    const auto iface = QString::fromLatin1(IFACE);

    // Connected as raw messages rather than through demarshalled types: the
    // compositor's structs would each need a registered metatype and a pair
    // of stream operators, for no gain over reading them where they arrive.
    bus.connect(service, path, iface, QStringLiteral("FocusChanged"),
                this, SLOT(onFocusChanged(QDBusMessage)));
    bus.connect(service, path, iface, QStringLiteral("WindowAdded"),
                this, SLOT(onWindowAdded(QDBusMessage)));
    bus.connect(service, path, iface, QStringLiteral("WindowRemoved"),
                this, SLOT(onWindowRemoved(QDBusMessage)));
    bus.connect(service, path, iface, QStringLiteral("WindowChanged"),
                this, SLOT(onWindowChanged(QDBusMessage)));
    bus.connect(service, path, iface, QStringLiteral("NotchChanged"),
                this, SLOT(onNotchChanged(QDBusMessage)));
    bus.connect(service, path, iface, QStringLiteral("ThemeChanged"),
                this, SLOT(onThemeChanged(QDBusMessage)));
}

void CompositorLink::onOwnerChanged(const QString &, const QString &, const QString &now)
{
    if (now.isEmpty()) {
        setConnected(false);
        m_windows.clear();
        m_focused.clear();
        takeNotch(false, m_notchX, m_notchWidth, m_notchHeight);
        emit windowsChanged();
        emit focusedWindowChanged();
        return;
    }
    refreshAll();
}

void CompositorLink::refreshAll()
{
    refreshWindows();
    refreshNotch();
    refreshTheme();
}

void CompositorLink::setConnected(bool connected)
{
    if (m_connected == connected) {
        return;
    }
    m_connected = connected;
    emit connectedChanged();
}

// Each refresh is a pending call with a watcher rather than a blocking one:
// the shell draws the bar on the same thread, and a compositor busy with a
// frame must never be able to stall it.
void CompositorLink::refreshWindows()
{
    auto *windows = new QDBusPendingCallWatcher(
        m_compositor->asyncCall(QStringLiteral("ListWindows")), this);
    connect(windows, &QDBusPendingCallWatcher::finished, this,
            [this](QDBusPendingCallWatcher *call) {
                call->deleteLater();
                const QDBusMessage reply = call->reply();
                if (reply.type() == QDBusMessage::ErrorMessage) {
                    setConnected(false);
                    return;
                }
                setConnected(true);
                m_windows = windowsFromArgument(firstArgument(reply).value<QDBusArgument>());
                emit windowsChanged();

                QVariantMap focused;
                for (const QVariant &window : std::as_const(m_windows)) {
                    const QVariantMap map = window.toMap();
                    if (map.value(QStringLiteral("focused")).toBool()) {
                        focused = map;
                        break;
                    }
                }
                if (focused != m_focused) {
                    m_focused = focused;
                    emit focusedWindowChanged();
                }
            });
}

void CompositorLink::refreshNotch()
{
    auto *notch = new QDBusPendingCallWatcher(
        m_compositor->asyncCall(QStringLiteral("Notch")), this);
    connect(notch, &QDBusPendingCallWatcher::finished, this,
            [this](QDBusPendingCallWatcher *call) {
                call->deleteLater();
                const QDBusMessage reply = call->reply();
                if (reply.type() == QDBusMessage::ErrorMessage) {
                    return;
                }
                const QDBusArgument argument = firstArgument(reply).value<QDBusArgument>();
                bool docked = false;
                int x = 0;
                int width = 0;
                int height = 0;
                argument.beginStructure();
                argument >> docked >> x >> width >> height;
                argument.endStructure();
                takeNotch(docked, x, width, height);
            });
}

void CompositorLink::refreshTheme()
{
    auto *theme = new QDBusPendingCallWatcher(
        m_compositor->asyncCall(QStringLiteral("Theme")), this);
    connect(theme, &QDBusPendingCallWatcher::finished, this,
            [this](QDBusPendingCallWatcher *call) {
                call->deleteLater();
                const QDBusMessage reply = call->reply();
                const QString theme = firstArgument(reply).toString();
                if (reply.type() == QDBusMessage::ErrorMessage || theme.isEmpty()
                    || theme == m_theme) {
                    return;
                }
                m_theme = theme;
                emit themeChanged();
            });
}

void CompositorLink::takeNotch(bool docked, int x, int width, int height)
{
    if (m_notchDocked == docked && m_notchX == x && m_notchWidth == width
        && m_notchHeight == height) {
        return;
    }
    m_notchDocked = docked;
    m_notchX = x;
    m_notchWidth = width;
    m_notchHeight = height;
    emit notchChanged();
}

void CompositorLink::setTheme(const QString &theme)
{
    if (theme != QStringLiteral("light") && theme != QStringLiteral("dark")) {
        return;
    }
    // Set locally as well as sent: the compositor answers with ThemeChanged,
    // but a tile that only moves once the round trip lands feels broken.
    if (m_theme != theme) {
        m_theme = theme;
        emit themeChanged();
    }
    m_compositor->asyncCall(QStringLiteral("SetTheme"), theme);
}

void CompositorLink::activateWindow(uint id)
{
    m_compositor->asyncCall(QStringLiteral("ActivateWindow"), id);
}

void CompositorLink::activateControl(uint id, const QString &control)
{
    m_compositor->asyncCall(QStringLiteral("ActivateControl"), id, control);
}

void CompositorLink::endSession()
{
    m_compositor->asyncCall(QStringLiteral("Quit"));
}

void CompositorLink::onFocusChanged(const QDBusMessage &message)
{
    setConnected(true);
    const QVariantList windows =
        windowsFromArgument(firstArgument(message).value<QDBusArgument>());
    const QVariantMap focused = windows.isEmpty() ? QVariantMap() : windows.first().toMap();
    if (focused != m_focused) {
        m_focused = focused;
        emit focusedWindowChanged();
    }
    // The list carries the focus flags, so it is now a frame out of date.
    refreshWindows();
}

void CompositorLink::onWindowAdded(const QDBusMessage &)
{
    refreshWindows();
}

void CompositorLink::onWindowRemoved(const QDBusMessage &)
{
    refreshWindows();
}

void CompositorLink::onWindowChanged(const QDBusMessage &message)
{
    const QVariantMap changed =
        windowFromArgument(firstArgument(message).value<QDBusArgument>());
    const uint id = changed.value(QStringLiteral("id")).toUInt();
    for (int index = 0; index < m_windows.size(); ++index) {
        if (m_windows.at(index).toMap().value(QStringLiteral("id")).toUInt() == id) {
            m_windows[index] = changed;
            emit windowsChanged();
            break;
        }
    }
    if (m_focused.value(QStringLiteral("id")).toUInt() == id) {
        m_focused = changed;
        emit focusedWindowChanged();
    }
}

void CompositorLink::onNotchChanged(const QDBusMessage &message)
{
    QDBusArgument argument = firstArgument(message).value<QDBusArgument>();
    bool docked = false;
    int x = 0;
    int width = 0;
    int height = 0;
    argument.beginStructure();
    argument >> docked >> x >> width >> height;
    argument.endStructure();
    takeNotch(docked, x, width, height);
}

void CompositorLink::onThemeChanged(const QDBusMessage &message)
{
    const QString theme = firstArgument(message).toString();
    if (theme.isEmpty() || theme == m_theme) {
        return;
    }
    m_theme = theme;
    emit themeChanged();
}

} // namespace BitUI
