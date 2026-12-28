// SPDX-License-Identifier: GPL-3.0-or-later
#include "colors.h"

#include <QApplication>
#include <QCommandLineParser>
#include <QDir>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQuickStyle>

int main(int argc, char **argv)
{
    const bool isPlasma = qgetenv("XDG_CURRENT_DESKTOP").split(':').contains("KDE");
    // Some setups choose a theme here that opens old X11 file dialogs. This one uses those of the desktop.
    if (!isPlasma) {
        qputenv("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");
    }
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("apklander-settings"));
    QApplication::setApplicationDisplayName(QStringLiteral("APKLander"));
    // Also the ID of the window, which desktops use to find the icon.
    QApplication::setDesktopFileName(QStringLiteral("io.github.drazere.APKLander"));

    QCommandLineParser arguments;
    arguments.setApplicationDescription(QCoreApplication::translate("main", "Manage Android apps and what they can use"));
    arguments.addHelpOption();
    arguments.addPositionalArgument(QStringLiteral("file"), QCoreApplication::translate("main", "An app file to install"),
                                    QStringLiteral("[file]"));
    arguments.process(app);

    // Outside of Plasma nothing chooses this, and Qt's own default looks out of place with Kirigami.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        QQuickStyle::setStyle(QStringLiteral("org.kde.desktop"));
        QQuickStyle::setFallbackStyle(QStringLiteral("Fusion"));
    }
    // Kirigami brings its own colors, so other styles would mix dark controls into a light window.
    if (!isPlasma) {
        QApplication::setStyle(QStringLiteral("breeze"));
        new Colors(&app);
    }
    // Many icon themes lack some of the icons used here.
    QIcon::setFallbackThemeName(QStringLiteral("breeze"));

    QQmlApplicationEngine engine;
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); },
                     Qt::QueuedConnection);
    if (const auto files = arguments.positionalArguments(); !files.isEmpty()) {
        engine.setInitialProperties({{QStringLiteral("file"), QUrl::fromUserInput(files.first(), QDir::currentPath(), QUrl::AssumeLocalFile)}});
    }
    engine.loadFromModule("io.github.drazere.apklander", "Main");
    return QApplication::exec();
}
