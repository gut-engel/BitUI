#include "config.h"

#include <QDebug>
#include <QDir>
#include <QFileInfo>
#include <QSettings>
#include <QStandardPaths>

namespace BitUI {

QStringList Config::knownModules()
{
    // The default order, which reads right to left as macOS's does: the
    // clock last, the Control Centre's own button just inside it.
    return {
        QStringLiteral("doNotDisturb"),
        QStringLiteral("bluetooth"),
        QStringLiteral("wifi"),
        QStringLiteral("volume"),
        QStringLiteral("battery"),
        QStringLiteral("controlcentre"),
        QStringLiteral("clock"),
    };
}

Config::Config(const QString &path, QObject *parent)
    : QObject(parent)
{
    QString file = path;
    if (file.isEmpty()) {
        file = QDir(QStandardPaths::writableLocation(QStandardPaths::ConfigLocation))
                   .filePath(QStringLiteral("bitui/shell.conf"));
    }

    // The default is also what an absent file gives, so there is exactly one
    // description of the bar's default shape.
    m_modules = knownModules();
    m_clockFormat = QStringLiteral("HH:mm");
    m_dateFormat = QStringLiteral("ddd d MMM");

    if (!QFileInfo::exists(file)) {
        return;
    }

    QSettings settings(file, QSettings::IniFormat);
    settings.beginGroup(QStringLiteral("bar"));
    m_barHeight = qBound(20, settings.value(QStringLiteral("height"), m_barHeight).toInt(), 64);
    m_clockFormat = settings.value(QStringLiteral("clockFormat"), m_clockFormat).toString();
    m_dateFormat = settings.value(QStringLiteral("dateFormat"), m_dateFormat).toString();

    const QString modules = settings.value(QStringLiteral("modules")).toString();
    if (!modules.isEmpty()) {
        const QStringList known = knownModules();
        QStringList wanted;
        const QStringList asked = modules.split(QLatin1Char(','), Qt::SkipEmptyParts);
        for (const QString &name : asked) {
            const QString trimmed = name.trimmed();
            // Matched case-insensitively against the names the bar knows, so
            // that `WiFi` and `wifi` are the same module, and spelled back as
            // the bar spells it.
            const int index = known.indexOf(trimmed, 0, Qt::CaseInsensitive);
            if (index < 0) {
                qWarning().noquote()
                    << "shell.conf: no status module called" << trimmed
                    << "— the bar knows:" << known.join(QStringLiteral(", "));
                continue;
            }
            if (!wanted.contains(known.at(index))) {
                wanted.append(known.at(index));
            }
        }
        if (!wanted.isEmpty()) {
            m_modules = wanted;
        }
    }
    settings.endGroup();
}

} // namespace BitUI
