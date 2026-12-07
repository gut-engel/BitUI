// bitui-shell: the global menu bar, the status area and the Control Centre.
//
// One process, two layer surfaces, and no window of its own. It is a client
// of the compositor like any other application, which is deliberate: the
// shell can crash, be restarted, or be replaced without taking the session
// with it, and everything it knows about the desktop it asks the compositor
// for over D-Bus.
#include <QCommandLineOption>
#include <QCommandLineParser>
#include <QFile>
#include <QFontDatabase>
#include <QQmlError>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickWindow>

#include "compositorlink.h"
#include "config.h"
#include "panels.h"
#include "system.h"
#include "theme.h"

using namespace BitUI;

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("bitui-shell"));
    app.setApplicationVersion(QStringLiteral("0.1.0"));
    app.setOrganizationName(QStringLiteral("BitUI"));
    app.setDesktopFileName(QStringLiteral("org.bitui.Shell"));

    QCommandLineParser parser;
    parser.setApplicationDescription(
        QStringLiteral("BitUI shell: the menu bar, the status area and the Control Centre"));
    parser.addHelpOption();
    parser.addVersionOption();
    QCommandLineOption configOption(QStringLiteral("config"),
                                    QStringLiteral("Path to shell.conf"),
                                    QStringLiteral("path"));
    parser.addOption(configOption);
    parser.process(app);

    // The same family the compositor rasterises its own text in, so that the
    // menu bar and the window controls' dialog are visibly one desktop.
    for (const QString &family : {QStringLiteral("Noto Sans"), QStringLiteral("Inter"),
                                  QStringLiteral("DejaVu Sans")}) {
        if (QFontDatabase::families().contains(family)) {
            QFont font = app.font();
            font.setFamily(family);
            app.setFont(font);
            break;
        }
    }

    Config config(parser.value(configOption));
    CompositorLink compositor;
    System system(&config);
    Theme theme(&compositor);
    Panels panels;

    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty(QStringLiteral("Compositor"), &compositor);
    engine.rootContext()->setContextProperty(QStringLiteral("Sys"), &system);
    engine.rootContext()->setContextProperty(QStringLiteral("Panels"), &panels);
    engine.rootContext()->setContextProperty(QStringLiteral("Conf"), &config);
    engine.rootContext()->setContextProperty(QStringLiteral("Theme"), &theme);

    fprintf(stderr, "[dbg] loading; resource exists: %d\n",
            QFile::exists(QStringLiteral(":/bitui-shell/qml/main.qml")));
    QObject::connect(&engine, &QQmlApplicationEngine::warnings, &app,
                     [](const QList<QQmlError> &errors) {
                         for (const QQmlError &error : errors) {
                             fprintf(stderr, "[qml] %s\n", qPrintable(error.toString()));
                         }
                     });
    engine.load(QUrl(QStringLiteral("qrc:/bitui-shell/qml/main.qml")));
    fprintf(stderr, "[dbg] roots: %lld\n", (long long)engine.rootObjects().size());
    if (engine.rootObjects().isEmpty()) {
        qCritical("the shell's QML would not load");
        return 1;
    }

    for (QObject *root : engine.rootObjects()) {
        qInfo() << "root:" << root << "children:" << root->children().size();
        for (QObject *child : root->children()) {
            qInfo() << "  child:" << child;
        }
        qInfo() << "  bar property:" << root->property("bar");
    }
    return app.exec();
}
