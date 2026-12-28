// SPDX-License-Identifier: GPL-3.0-or-later
#include "colors.h"

#include <KColorSchemeManager>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QDBusVariant>
#include <QModelIndex>

using namespace Qt::StringLiterals;

namespace
{
const QString PORTAL = u"org.freedesktop.portal.Desktop"_s;
const QString PATH = u"/org/freedesktop/portal/desktop"_s;
const QString INTERFACE = u"org.freedesktop.portal.Settings"_s;
const QString SPACE = u"org.freedesktop.appearance"_s;
const QString KEY = u"color-scheme"_s;
constexpr uint DARK = 1;
}

Colors::Colors(QObject *parent)
    : QObject(parent)
{
    KColorSchemeManager::instance()->setAutosaveChanges(false);
    auto bus = QDBusConnection::sessionBus();
    bus.connect(PORTAL, PATH, INTERFACE, u"SettingChanged"_s, this,
                SLOT(settingChanged(QString, QString, QDBusVariant)));

    // The newer ReadOne isn't everywhere yet. This one wraps the value once more.
    auto message = QDBusMessage::createMethodCall(PORTAL, PATH, INTERFACE, u"Read"_s);
    message.setArguments({SPACE, KEY});
    auto watcher = new QDBusPendingCallWatcher(bus.asyncCall(message), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this, watcher] {
        watcher->deleteLater();
        const QDBusPendingReply<QDBusVariant> reply = *watcher;
        if (reply.isValid()) {
            settingChanged(SPACE, KEY, reply.value());
        }
    });
}

void Colors::settingChanged(const QString &space, const QString &key, const QDBusVariant &value)
{
    if (space != SPACE || key != KEY) {
        return;
    }
    auto inner = value.variant();
    if (inner.canConvert<QDBusVariant>()) {
        inner = inner.value<QDBusVariant>().variant();
    }
    const auto manager = KColorSchemeManager::instance();
    const auto name = inner.toUInt() == DARK ? u"BreezeDark"_s : u"BreezeLight"_s;
    manager->activateScheme(manager->indexForSchemeId(name));
}
