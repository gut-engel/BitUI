// What the user may change about the bar, read from
// `~/.config/bitui/shell.conf` (or `--config <path>`).
//
// An ini file read with QSettings, deliberately: the shell gets a
// dependency-free parser out of Qt, and the file stays something a person can
// edit in five seconds. The compositor's own TOML is a different file for a
// different program; nothing here needs to agree with it except the theme,
// and that is asked for over D-Bus rather than read twice.
//
//     [bar]
//     height=28
//     modules=controlcentre,battery,wifi,volume,clock
//     clockFormat=HH:mm
//     dateFormat=ddd d MMM
#pragma once

#include <QObject>
#include <QStringList>

namespace BitUI {

class Config : public QObject
{
    Q_OBJECT

    Q_PROPERTY(int barHeight READ barHeight CONSTANT)
    // The status area, left to right, from a fixed set of module names. An
    // unknown name is dropped with a warning rather than drawn as a gap.
    Q_PROPERTY(QStringList modules READ modules CONSTANT)
    Q_PROPERTY(QString clockFormat READ clockFormat CONSTANT)
    Q_PROPERTY(QString dateFormat READ dateFormat CONSTANT)

public:
    explicit Config(const QString &path, QObject *parent = nullptr);

    /// Every module name the bar knows how to draw, in the order it uses when
    /// the file says nothing.
    static QStringList knownModules();

    int barHeight() const { return m_barHeight; }
    QStringList modules() const { return m_modules; }
    QString clockFormat() const { return m_clockFormat; }
    QString dateFormat() const { return m_dateFormat; }

private:
    int m_barHeight = 28;
    QStringList m_modules;
    QString m_clockFormat;
    QString m_dateFormat;
};

} // namespace BitUI
