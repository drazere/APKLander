// SPDX-License-Identifier: GPL-3.0-or-later
#include "colors.h"

#include <QApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQuickStyle>

int main(int argc, char **argv)
{
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("apklander-settings"));
    QApplication::setApplicationDisplayName(QStringLiteral("APKLander"));
    // Also the ID of the window, which desktops use to find the icon.
    QApplication::setDesktopFileName(QStringLiteral("io.github.drazere.APKLander"));

    // Outside of Plasma nothing chooses this, and Qt's own default looks out of place with Kirigami.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        QQuickStyle::setStyle(QStringLiteral("org.kde.desktop"));
        QQuickStyle::setFallbackStyle(QStringLiteral("Fusion"));
    }
    // Kirigami brings its own colors, so other styles would mix dark controls into a light window.
    if (!qgetenv("XDG_CURRENT_DESKTOP").split(':').contains("KDE")) {
        QApplication::setStyle(QStringLiteral("breeze"));
        new Colors(&app);
    }
    // Many icon themes lack some of the icons used here.
    QIcon::setFallbackThemeName(QStringLiteral("breeze"));

    QQmlApplicationEngine engine;
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); },
                     Qt::QueuedConnection);
    engine.loadFromModule("io.github.drazere.apklander", "Main");
    return QApplication::exec();
}
