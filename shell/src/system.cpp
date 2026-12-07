#include "system.h"

#include "config.h"

#include <QDBusConnection>
#include <QDBusInterface>
#include <QDBusMessage>
#include <QDateTime>
#include <QDebug>
#include <QDir>
#include <QFile>
#include <QProcess>
#include <QStandardPaths>

namespace BitUI {

namespace {

/// How often the cheap readings — four small files — are taken again.
constexpr int POLL_MS = 3000;

QString readFirstLine(const QString &path)
{
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly | QIODevice::Text)) {
        return QString();
    }
    return QString::fromLatin1(file.readLine()).trimmed();
}

bool writeLine(const QString &path, const QString &value)
{
    QFile file(path);
    if (!file.open(QIODevice::WriteOnly | QIODevice::Text)) {
        return false;
    }
    return file.write(value.toLatin1()) > 0;
}

/// The first `/sys/class/rfkill/*` of this type, or empty when the machine
/// has no such radio.
QString findRfkill(const QString &type)
{
    const QDir rfkill(QStringLiteral("/sys/class/rfkill"));
    const QStringList entries = rfkill.entryList(QDir::Dirs | QDir::NoDotAndDotDot);
    for (const QString &entry : entries) {
        if (readFirstLine(rfkill.filePath(entry + QStringLiteral("/type"))) == type) {
            return rfkill.filePath(entry);
        }
    }
    return QString();
}

} // namespace

System::System(const Config *config, QObject *parent)
    : QObject(parent)
{
    m_clockFormat = config ? config->clockFormat() : QStringLiteral("HH:mm");
    m_dateFormat = config ? config->dateFormat() : QStringLiteral("ddd d MMM");

    findDevices();
    readClock();
    readBattery();
    readBrightness();
    readRadios();
    readVolume();

    connect(&m_timer, &QTimer::timeout, this, &System::tick);
    m_timer.start(POLL_MS);
}

void System::findDevices()
{
    // The battery: the first `power_supply` that is one. A desktop has none,
    // and then the bar simply has no battery module.
    const QDir supplies(QStringLiteral("/sys/class/power_supply"));
    const QStringList entries = supplies.entryList(QDir::Dirs | QDir::NoDotAndDotDot);
    for (const QString &entry : entries) {
        const QString path = supplies.filePath(entry);
        if (readFirstLine(path + QStringLiteral("/type")) == QStringLiteral("Battery")
            && QFile::exists(path + QStringLiteral("/capacity"))) {
            m_batteryPath = path;
            break;
        }
    }

    const QDir backlights(QStringLiteral("/sys/class/backlight"));
    const QStringList screens = backlights.entryList(QDir::Dirs | QDir::NoDotAndDotDot);
    if (!screens.isEmpty()) {
        m_brightnessDevice = screens.first();
        m_brightnessMax = readFirstLine(backlights.filePath(
                                           m_brightnessDevice + QStringLiteral("/max_brightness")))
                              .toInt();
        if (m_brightnessMax <= 0) {
            m_brightnessDevice.clear();
        }
    }

    m_wifiRfkill = findRfkill(QStringLiteral("wlan"));
    m_bluetoothRfkill = findRfkill(QStringLiteral("bluetooth"));

    m_hasAudio = !QStandardPaths::findExecutable(QStringLiteral("wpctl")).isEmpty();
}

void System::tick()
{
    readClock();
    readBattery();
    readBrightness();
    readRadios();
    if (m_watching) {
        readVolume();
    }
}

void System::setWatching(bool watching)
{
    m_watching = watching;
    if (watching) {
        readVolume();
    }
}

void System::readClock()
{
    const QDateTime now = QDateTime::currentDateTime();
    const QString time = now.toString(m_clockFormat);
    const QString date = now.toString(m_dateFormat);
    if (time == m_timeText && date == m_dateText) {
        return;
    }
    m_timeText = time;
    m_dateText = date;
    emit clockChanged();
}

void System::readBattery()
{
    if (m_batteryPath.isEmpty()) {
        return;
    }
    const int percent =
        qBound(0, readFirstLine(m_batteryPath + QStringLiteral("/capacity")).toInt(), 100);
    const QString status = readFirstLine(m_batteryPath + QStringLiteral("/status"));
    const bool charging = status == QStringLiteral("Charging");
    const bool full = status == QStringLiteral("Full");
    if (percent == m_batteryPercent && charging == m_batteryCharging && full == m_batteryFull) {
        return;
    }
    m_batteryPercent = percent;
    m_batteryCharging = charging;
    m_batteryFull = full;
    emit batteryChanged();
}

void System::readBrightness()
{
    if (m_brightnessDevice.isEmpty()) {
        return;
    }
    const QString path = QStringLiteral("/sys/class/backlight/") + m_brightnessDevice;
    const int raw = readFirstLine(path + QStringLiteral("/brightness")).toInt();
    const int percent = qBound(0, qRound(100.0 * raw / m_brightnessMax), 100);
    if (percent == m_brightness) {
        return;
    }
    m_brightness = percent;
    emit brightnessChanged();
}

void System::readRadios()
{
    // `soft` is the switch this shell can touch; `hard` is a physical switch
    // or a firmware block, which it cannot. Either one off means off.
    const auto blocked = [](const QString &rfkill) {
        return readFirstLine(rfkill + QStringLiteral("/soft")).toInt() != 0
            || readFirstLine(rfkill + QStringLiteral("/hard")).toInt() != 0;
    };

    bool wifi = m_wifiEnabled;
    bool bluetooth = m_bluetoothEnabled;
    if (!m_wifiRfkill.isEmpty()) {
        wifi = !blocked(m_wifiRfkill);
    }
    if (!m_bluetoothRfkill.isEmpty()) {
        bluetooth = !blocked(m_bluetoothRfkill);
    }
    if (wifi == m_wifiEnabled && bluetooth == m_bluetoothEnabled) {
        return;
    }
    m_wifiEnabled = wifi;
    m_bluetoothEnabled = bluetooth;
    emit radiosChanged();
}

void System::readVolume()
{
    if (!m_hasAudio) {
        return;
    }
    // WirePlumber's own client, rather than a library: one short-lived
    // process every few seconds while the Control Centre is open is cheaper
    // for the session than linking a sound server's client API into the
    // shell, and it is the same answer.
    auto *wpctl = new QProcess(this);
    connect(wpctl, &QProcess::finished, this, [this, wpctl](int code, QProcess::ExitStatus) {
        wpctl->deleteLater();
        if (code != 0) {
            if (m_hasAudio) {
                m_hasAudio = false;
                emit audioChanged();
            }
            return;
        }
        // "Volume: 0.42" or "Volume: 0.42 [MUTED]"
        const QString out = QString::fromLatin1(wpctl->readAllStandardOutput()).trimmed();
        const QStringList parts = out.split(QLatin1Char(' '), Qt::SkipEmptyParts);
        if (parts.size() < 2) {
            return;
        }
        const int percent = qBound(0, qRound(parts.at(1).toDouble() * 100.0), 100);
        const bool muted = out.contains(QStringLiteral("MUTED"));
        if (percent == m_volume && muted == m_muted) {
            return;
        }
        m_volume = percent;
        m_muted = muted;
        emit audioChanged();
    });
    wpctl->start(QStringLiteral("wpctl"),
                 {QStringLiteral("get-volume"), QStringLiteral("@DEFAULT_AUDIO_SINK@")});
}

void System::setVolume(int percent)
{
    if (!m_hasAudio) {
        return;
    }
    percent = qBound(0, percent, 100);
    if (percent != m_volume) {
        // Moved here first: a slider that waits for the sound server to
        // answer before it moves is a slider that fights the finger on it.
        m_volume = percent;
        emit audioChanged();
    }
    QProcess::startDetached(QStringLiteral("wpctl"),
                            {QStringLiteral("set-volume"),
                             QStringLiteral("@DEFAULT_AUDIO_SINK@"),
                             QString::number(percent) + QStringLiteral("%")});
}

void System::toggleMute()
{
    if (!m_hasAudio) {
        return;
    }
    m_muted = !m_muted;
    emit audioChanged();
    QProcess::startDetached(QStringLiteral("wpctl"),
                            {QStringLiteral("set-mute"),
                             QStringLiteral("@DEFAULT_AUDIO_SINK@"),
                             QStringLiteral("toggle")});
}

void System::setBrightness(int percent)
{
    if (m_brightnessDevice.isEmpty()) {
        return;
    }
    percent = qBound(1, percent, 100);
    const int raw = qMax(1, qRound(m_brightnessMax * percent / 100.0));
    if (percent != m_brightness) {
        m_brightness = percent;
        emit brightnessChanged();
    }

    // logind first: it is the one path that works for an ordinary user,
    // because the session owns the backlight. Writing the file needs root,
    // which is only how BitUI runs on a TTY today.
    QDBusInterface session(QStringLiteral("org.freedesktop.login1"),
                           QStringLiteral("/org/freedesktop/login1/session/auto"),
                           QStringLiteral("org.freedesktop.login1.Session"),
                           QDBusConnection::systemBus());
    const QDBusMessage reply = session.call(QStringLiteral("SetBrightness"),
                                            QStringLiteral("backlight"),
                                            m_brightnessDevice,
                                            static_cast<uint>(raw));
    if (reply.type() != QDBusMessage::ErrorMessage) {
        return;
    }
    if (writeLine(QStringLiteral("/sys/class/backlight/") + m_brightnessDevice
                      + QStringLiteral("/brightness"),
                  QString::number(raw))) {
        return;
    }
    refuse(tr("the screen brightness is not this session's to set"));
    readBrightness();
}

void System::setRadio(const QString &rfkill, bool enabled, const QString &what)
{
    if (rfkill.isEmpty()) {
        return;
    }
    if (!writeLine(rfkill + QStringLiteral("/soft"), enabled ? QStringLiteral("0")
                                                             : QStringLiteral("1"))) {
        // No rfkill privileges: say so and put the switch back where the
        // kernel says it is, rather than leaving it where it was pushed.
        refuse(tr("%1 is not this session's to switch").arg(what));
    }
    readRadios();
}

void System::setWifiEnabled(bool enabled)
{
    setRadio(m_wifiRfkill, enabled, tr("Wi-Fi"));
}

void System::setBluetoothEnabled(bool enabled)
{
    setRadio(m_bluetoothRfkill, enabled, tr("Bluetooth"));
}

void System::setDoNotDisturb(bool enabled)
{
    if (m_doNotDisturb == enabled) {
        return;
    }
    m_doNotDisturb = enabled;
    emit doNotDisturbChanged();
}

void System::refuse(const QString &what)
{
    m_lastRefusal = what;
    emit lastRefusalChanged();
    qWarning().noquote() << "refused:" << what;
}

void System::callLogind(const QString &method, bool interactive)
{
    QDBusInterface manager(QStringLiteral("org.freedesktop.login1"),
                           QStringLiteral("/org/freedesktop/login1"),
                           QStringLiteral("org.freedesktop.login1.Manager"),
                           QDBusConnection::systemBus());
    const QDBusMessage reply = manager.call(method, interactive);
    if (reply.type() == QDBusMessage::ErrorMessage) {
        refuse(tr("%1 was refused: %2").arg(method, reply.errorMessage()));
    }
}

void System::suspend()
{
    callLogind(QStringLiteral("Suspend"), true);
}

void System::restart()
{
    callLogind(QStringLiteral("Reboot"), true);
}

void System::shutDown()
{
    callLogind(QStringLiteral("PowerOff"), true);
}

} // namespace BitUI
