// The things the status area and the Control Centre show: the clock, the
// battery, the volume, the screen brightness, the radios, and the power
// actions.
//
// Each of these is read from the plainest source that is actually there on a
// Linux system, and nothing is shown that could not be read: `hasBattery`,
// `hasAudio` and the rest are false when the source is missing, and the bar
// then leaves that module out entirely rather than drawing a dash.
//
// Polling, not watching. A desktop that watched udev, PipeWire and logind for
// these five numbers would carry three more libraries and a lot of state for
// a reading that is stale by at most a couple of seconds either way. The
// timer runs at a slow interval and the expensive one — the audio server,
// which is the only reading that needs a process — is only polled while the
// Control Centre is on screen.
#pragma once

#include <QObject>
#include <QString>
#include <QTimer>

namespace BitUI {

class Config;

class System : public QObject
{
    Q_OBJECT

    Q_PROPERTY(QString timeText READ timeText NOTIFY clockChanged)
    Q_PROPERTY(QString dateText READ dateText NOTIFY clockChanged)

    Q_PROPERTY(bool hasBattery READ hasBattery NOTIFY batteryChanged)
    Q_PROPERTY(int batteryPercent READ batteryPercent NOTIFY batteryChanged)
    Q_PROPERTY(bool batteryCharging READ batteryCharging NOTIFY batteryChanged)
    Q_PROPERTY(bool batteryFull READ batteryFull NOTIFY batteryChanged)

    Q_PROPERTY(bool hasAudio READ hasAudio NOTIFY audioChanged)
    Q_PROPERTY(int volume READ volume WRITE setVolume NOTIFY audioChanged)
    Q_PROPERTY(bool muted READ muted NOTIFY audioChanged)

    Q_PROPERTY(bool hasBrightness READ hasBrightness NOTIFY brightnessChanged)
    Q_PROPERTY(int brightness READ brightness WRITE setBrightness NOTIFY brightnessChanged)

    Q_PROPERTY(bool hasWifi READ hasWifi NOTIFY radiosChanged)
    Q_PROPERTY(bool wifiEnabled READ wifiEnabled WRITE setWifiEnabled NOTIFY radiosChanged)
    Q_PROPERTY(bool hasBluetooth READ hasBluetooth NOTIFY radiosChanged)
    Q_PROPERTY(bool bluetoothEnabled READ bluetoothEnabled WRITE setBluetoothEnabled NOTIFY radiosChanged)

    // Local to the shell until notifications exist to suppress (ROADMAP M7).
    Q_PROPERTY(bool doNotDisturb READ doNotDisturb WRITE setDoNotDisturb NOTIFY doNotDisturbChanged)

    // The last thing that would not do what it was asked, for the Control
    // Centre to show in place of pretending the switch moved. Empty when
    // everything asked for has worked.
    Q_PROPERTY(QString lastRefusal READ lastRefusal NOTIFY lastRefusalChanged)

public:
    explicit System(const Config *config, QObject *parent = nullptr);

    QString timeText() const { return m_timeText; }
    QString dateText() const { return m_dateText; }

    bool hasBattery() const { return !m_batteryPath.isEmpty(); }
    int batteryPercent() const { return m_batteryPercent; }
    bool batteryCharging() const { return m_batteryCharging; }
    bool batteryFull() const { return m_batteryFull; }

    bool hasAudio() const { return m_hasAudio; }
    int volume() const { return m_volume; }
    bool muted() const { return m_muted; }

    bool hasBrightness() const { return !m_brightnessDevice.isEmpty(); }
    int brightness() const { return m_brightness; }

    bool hasWifi() const { return !m_wifiRfkill.isEmpty(); }
    bool wifiEnabled() const { return m_wifiEnabled; }
    bool hasBluetooth() const { return !m_bluetoothRfkill.isEmpty(); }
    bool bluetoothEnabled() const { return m_bluetoothEnabled; }

    bool doNotDisturb() const { return m_doNotDisturb; }
    QString lastRefusal() const { return m_lastRefusal; }

    void setVolume(int percent);
    void setBrightness(int percent);
    void setWifiEnabled(bool enabled);
    void setBluetoothEnabled(bool enabled);
    void setDoNotDisturb(bool enabled);

    Q_INVOKABLE void toggleMute();
    // Called when the Control Centre opens and closes: the readings that
    // cost a process are only taken while someone is looking at them.
    Q_INVOKABLE void setWatching(bool watching);

    Q_INVOKABLE void suspend();
    Q_INVOKABLE void restart();
    Q_INVOKABLE void shutDown();

signals:
    void clockChanged();
    void batteryChanged();
    void audioChanged();
    void brightnessChanged();
    void radiosChanged();
    void doNotDisturbChanged();
    void lastRefusalChanged();

private:
    void findDevices();
    void tick();
    void readClock();
    void readBattery();
    void readBrightness();
    void readRadios();
    void readVolume();
    void refuse(const QString &what);
    void setRadio(const QString &rfkill, bool enabled, const QString &what);
    void callLogind(const QString &method, bool interactive);

    QTimer m_timer;
    bool m_watching = false;

    QString m_timeText;
    QString m_dateText;
    QString m_clockFormat;
    QString m_dateFormat;

    QString m_batteryPath;
    int m_batteryPercent = 0;
    bool m_batteryCharging = false;
    bool m_batteryFull = false;

    bool m_hasAudio = false;
    int m_volume = 0;
    bool m_muted = false;

    QString m_brightnessDevice;
    int m_brightnessMax = 0;
    int m_brightness = 0;

    QString m_wifiRfkill;
    bool m_wifiEnabled = false;
    QString m_bluetoothRfkill;
    bool m_bluetoothEnabled = false;

    bool m_doNotDisturb = false;
    QString m_lastRefusal;
};

} // namespace BitUI
