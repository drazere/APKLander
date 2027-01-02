// SPDX-License-Identifier: GPL-3.0-or-later
#include "daemon.h"

#include <KWaylandExtras>
#include <KWindowSystem>
#include <kwindowsystem_version.h>
#include <QClipboard>
#include <QDBusArgument>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusServiceWatcher>
#include <QDBusVariant>
#include <QDir>
#include <QFileInfo>
#include <QFuture>
#include <QGuiApplication>
#include <QUrl>
#include <algorithm>
#include <limits>

using namespace Qt::StringLiterals;

const QString Daemon::NAME = u"io.github.drazere.APKLander"_s;
const QString Daemon::PATH = u"/io/github/drazere/APKLander"_s;

namespace
{
/// Opening an app can include starting Android.
constexpr int TIMEOUT_MS = 6 * 60 * 1000;

QByteArray read(const QString &path)
{
    QFile file(path);
    return file.open(QIODevice::ReadOnly) ? file.readAll().trimmed() : QByteArray();
}
}

Daemon::Daemon(QObject *parent)
    : QObject(parent)
{
    auto bus = QDBusConnection::sessionBus();
    bus.connect(NAME, PATH, NAME, u"SettingsChanged"_s, this, SLOT(loadSettings()));
    bus.connect(NAME, PATH, NAME, u"AppsChanged"_s, this, SLOT(loadApps()));
    bus.connect(NAME, PATH, NAME, u"StatusChanged"_s, this, SLOT(loadStatus()));
    bus.connect(NAME, PATH, NAME, u"ExtrasChanged"_s, this, SLOT(loadExtras()));
    bus.connect(NAME, PATH, NAME, u"InstallProgress"_s, this, SLOT(setProgress(QString, uint)));
    bus.connect(NAME, PATH, NAME, u"DownloadProgress"_s, this, SLOT(setDownload(qulonglong, qulonglong, qulonglong)));

    auto watcher = new QDBusServiceWatcher(NAME, bus, QDBusServiceWatcher::WatchForOwnerChange, this);
    connect(watcher, &QDBusServiceWatcher::serviceRegistered, this, &Daemon::load);
    connect(watcher, &QDBusServiceWatcher::serviceUnregistered, this, [this] { setState(Stopped); });
    load();
}

void Daemon::load()
{
    loadStatus();
    loadSettings();
    loadApps();
    loadExtras();
}

void Daemon::setState(State state)
{
    if (m_state != state) {
        m_state = state;
        Q_EMIT stateChanged();
        if (state == Stopped) {
            m_settings.clear();
            m_fixed.clear();
            m_apps.clear();
            m_extras.clear();
            m_android.clear();
            m_problem.clear();
            m_waydroid.clear();
            m_hasOldFixes = false;
            m_changing.clear();
            Q_EMIT settingsChanged();
            Q_EMIT appsChanged();
            Q_EMIT extrasChanged();
            Q_EMIT statusChanged();
        }
    }
}

void Daemon::call(const QString &method, const QVariantList &arguments, const Handler &onReply)
{
    auto message = QDBusMessage::createMethodCall(NAME, PATH, NAME, method);
    message.setArguments(arguments);
    auto watcher = new QDBusPendingCallWatcher(QDBusConnection::sessionBus().asyncCall(message, TIMEOUT_MS), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this, watcher, onReply] {
        watcher->deleteLater();
        const auto reply = watcher->reply();
        if (reply.type() != QDBusMessage::ErrorMessage) {
            setState(Running);
            if (onReply) {
                onReply(reply);
            }
            return;
        }
        // The daemon's own errors are all called "Failed". Others mean that it isn't there, or couldn't start.
        if (watcher->error().type() != QDBusError::Failed && !QDBusConnection::sessionBus().interface()->isServiceRegistered(NAME)) {
            setState(Stopped);
            if (watcher->error().type() != QDBusError::ServiceUnknown) {
                m_problem = reply.errorMessage();
                Q_EMIT statusChanged();
            }
        } else {
            Q_EMIT failed(reply.errorMessage());
        }
    });
}

void Daemon::ask(const QString &method, const QVariantList &arguments, QObject *context, const Handler &onReply, const ErrorHandler &onError)
{
    auto message = QDBusMessage::createMethodCall(NAME, PATH, NAME, method);
    message.setArguments(arguments);
    constexpr int NO_LIMIT = std::numeric_limits<int>::max();
    auto watcher = new QDBusPendingCallWatcher(QDBusConnection::sessionBus().asyncCall(message, NO_LIMIT), context);
    connect(watcher, &QDBusPendingCallWatcher::finished, context, [watcher, onReply, onError] {
        watcher->deleteLater();
        if (const auto reply = watcher->reply(); reply.type() == QDBusMessage::ErrorMessage) {
            onError(reply.errorMessage());
        } else {
            onReply(reply);
        }
    });
}

void Daemon::measure()
{
    call(u"Usage"_s, {}, [this](const QDBusMessage &reply) {
        auto usage = qdbus_cast<QVariantMap>(reply.arguments().value(0));
        const auto used = usage.take(u"used"_s).toULongLong();
        const auto elapsed = m_cpuMeasured.isValid() ? m_cpuMeasured.nsecsElapsed() / 1000 : 0;
        // It starts from zero when Android does. Old measurements would say what happened long ago.
        if (elapsed > 0 && elapsed < 5'000'000 && used >= m_cpuUsed) {
            usage.insert(u"busy"_s, double(used - m_cpuUsed) / double(elapsed));
        }
        m_cpuUsed = used;
        m_cpuMeasured.start();
        m_usage = usage;
        Q_EMIT usageChanged();
    });
}

void Daemon::measureApps()
{
    call(u"RunningApps"_s, {}, [this](const QDBusMessage &reply) {
        const auto apps = qdbus_cast<QList<QVariantMap>>(reply.arguments().value(0));
        const auto packageOf = [](const auto &app) { return app.toMap().value(u"package"_s).toString(); };
        // Someone may be about to click on one of them.
        QHash<QString, qsizetype> places;
        for (const auto &app : std::as_const(m_running)) {
            places.insert(packageOf(app), places.size());
        }
        const bool sameApps = apps.size() == places.size() && std::ranges::all_of(apps, [&](const QVariantMap &app) {
            return places.contains(app.value(u"package"_s).toString());
        });
        m_running.clear();
        m_running.resize(apps.size());
        for (qsizetype i = 0; i < apps.size(); ++i) {
            m_running[sameApps ? places.value(apps[i].value(u"package"_s).toString()) : i] = apps[i];
        }
        Q_EMIT runningChanged();
    });
}

void Daemon::loadPackages()
{
    call(u"Packages"_s, {}, [this](const QDBusMessage &reply) {
        const auto packages = qdbus_cast<QList<QVariantMap>>(reply.arguments().value(0));
        m_packages = QVariantList(packages.begin(), packages.end());
        Q_EMIT packagesChanged();
    });
}

void Daemon::setEnabled(const QStringList &packages, bool enabled)
{
    call(u"SetEnabled"_s, {packages, enabled}, [this](const QDBusMessage &) { loadPackages(); });
}

void Daemon::stopUnused()
{
    call(u"StopUnused"_s, {}, [this](const QDBusMessage &reply) {
        Q_EMIT endedUnused(reply.arguments().value(0).toInt());
        measureApps();
    });
}

void Daemon::loadStatus()
{
    call(u"Status"_s, {}, [this](const QDBusMessage &reply) {
        const auto status = qdbus_cast<QVariantMap>(reply.arguments().value(0));
        m_android = status.value(u"android"_s).toString();
        m_problem = status.value(u"problem"_s).toString();
        m_waydroid = status.value(u"waydroid"_s).toString();
        m_hasOldFixes = status.value(u"old_fixes"_s).toBool();
        m_changing = status.value(u"changing"_s).toString();
        Q_EMIT statusChanged();
    });
}

void Daemon::loadSettings()
{
    call(u"Fixed"_s, {}, [this](const QDBusMessage &reply) {
        m_fixed = reply.arguments().value(0).toStringList();
        Q_EMIT settingsChanged();
    });
    call(u"Settings"_s, {}, [this](const QDBusMessage &reply) {
        m_settings = qdbus_cast<QVariantMap>(reply.arguments().value(0));
        Q_EMIT settingsChanged();
    });
}

void Daemon::loadApps()
{
    call(u"Apps"_s, {}, [this](const QDBusMessage &reply) {
        m_apps.clear();
        auto apps = qdbus_cast<QList<QVariantMap>>(reply.arguments().value(0));
        for (auto &app : apps) {
            // The time makes QML load a changed icon again.
            const QFileInfo icon(app.value(u"icon"_s).toString());
            auto url = QUrl::fromLocalFile(icon.filePath());
            url.setQuery(QString::number(icon.lastModified().toMSecsSinceEpoch()));
            app.insert(u"icon"_s, url);
            m_apps.insert(app.value(u"package"_s).toString(), app);
        }
        Q_EMIT appsChanged();
    });
}

void Daemon::loadExtras()
{
    call(u"Extras"_s, {}, [this](const QDBusMessage &reply) {
        m_extras = qdbus_cast<QVariantMap>(reply.arguments().value(0));
        // Another Android would have another number.
        if (m_extras[u"google-play"_s] == u"missing"_s && !m_googleId.isEmpty()) {
            m_googleId.clear();
            Q_EMIT googleIdChanged();
        }
        Q_EMIT extrasChanged();
    });
}

void Daemon::setProgress(const QString &name, uint percent)
{
    if (name == u"android"_s || name == u"waydroid"_s || m_extras.contains(name)) {
        m_progress.insert(name, percent / 100.0);
        Q_EMIT progressChanged();
    }
}

void Daemon::setDownload(qulonglong done, qulonglong total, qulonglong perSecond)
{
    const QLocale locale;
    const auto size = [&locale](qulonglong bytes) {
        return locale.formattedDataSize(qint64(bytes), bytes < 1'000'000'000 ? 0 : 1, QLocale::DataSizeSIFormat);
    };
    if (done >= total) {
        m_downloadDetails.clear();
    } else if (perSecond == 0) {
        m_downloadDetails = tr("%1 of %2, waiting for the server").arg(size(done), size(total));
    } else {
        const qulonglong minutes = (total - done) / perSecond / 60 + 1;
        const QString left = minutes == 1 ? tr("about a minute left")
            : minutes <= 90               ? tr("about %1 minutes left").arg(minutes)
                                          : tr("about %1 hours left").arg((minutes + 59) / 60);
        const QString speed = locale.formattedDataSize(qint64(perSecond), perSecond < 1'000'000 ? 0 : 1, QLocale::DataSizeSIFormat);
        m_downloadDetails = tr("%1 of %2, %3/s, %4").arg(size(done), size(total), speed, left);
    }
    Q_EMIT progressChanged();
}

void Daemon::add(const QString &extra)
{
    m_downloadDetails.clear();
    setProgress(extra, 0);
    ask(u"Add"_s, {extra}, this, [this, extra](const QDBusMessage &) { Q_EMIT added(extra); }, [this](const QString &error) { Q_EMIT failed(error); });
}

void Daemon::remove(const QString &extra)
{
    setProgress(extra, 0);
    ask(u"Remove"_s, {extra}, this, [](const QDBusMessage &) {}, [this](const QString &error) { Q_EMIT failed(error); });
}

void Daemon::askGoogleId()
{
    const auto onReply = [this](const QDBusMessage &reply) {
        m_googleId = reply.arguments().value(0).toString();
        Q_EMIT googleIdChanged();
    };
    // Android doesn't have one at first, so this isn't a problem to show.
    ask(u"GoogleId"_s, {}, this, onReply, [](const QString &) {});
}

void Daemon::copy(const QString &text)
{
    QGuiApplication::clipboard()->setText(text);
}

void Daemon::startAndroid()
{
    call(u"StartAndroid"_s, {});
}

void Daemon::sleep()
{
    call(u"Sleep"_s, {});
}

void Daemon::hibernate()
{
    call(u"Hibernate"_s, {});
}

void Daemon::changeWaydroid(const QString &name)
{
    m_downloadDetails.clear();
    setProgress(u"waydroid"_s, 0);
    ask(u"ChangeWaydroid"_s, {name}, this, [](const QDBusMessage &) {}, [this](const QString &error) { Q_EMIT failed(error); });
}

void Daemon::download(bool google, const QString &waydroid)
{
    m_downloadDetails.clear();
    setProgress(u"android"_s, 0);
    const auto setProblem = [this](const QString &problem) {
        m_downloadProblem = problem;
        Q_EMIT statusChanged();
    };
    setProblem({});
    ask(u"Download"_s, {google, waydroid}, this, [](const QDBusMessage &) {}, setProblem);
}

void Daemon::stopAndroid()
{
    call(u"StopAndroid"_s, {});
}

bool Daemon::hasBattery()
{
    const QDir supplies(u"/sys/class/power_supply"_s);
    const auto names = supplies.entryList(QDir::Dirs | QDir::NoDotAndDotDot);
    return std::ranges::any_of(names, [&supplies](const QString &name) {
        const auto supply = supplies.filePath(name);
        // Mice and the like have batteries too.
        return read(supply + u"/type"_s) == "Battery" && read(supply + u"/scope"_s) != "Device";
    });
}

void Daemon::set(const QString &key, const QVariant &value)
{
    call(u"Set"_s, {key, QVariant::fromValue(QDBusVariant(value))});
}

void Daemon::open(const QString &package, QWindow *window)
{
    if (!KWindowSystem::isPlatformWayland() || !window) {
        return call(u"Open"_s, {package, QString()});
    }
    const auto openWithToken = [this, package](const QString &token) { call(u"Open"_s, {package, token}); };
#if KWINDOWSYSTEM_VERSION >= QT_VERSION_CHECK(6, 19, 0)
    KWaylandExtras::xdgActivationToken(window, NAME).then(this, openWithToken);
#else
    connect(
        KWaylandExtras::self(), &KWaylandExtras::xdgActivationTokenArrived, this,
        [openWithToken](int, const QString &token) { openWithToken(token); }, Qt::SingleShotConnection);
    KWaylandExtras::requestXdgActivationToken(window, KWaylandExtras::lastInputSerial(window), NAME);
#endif
}

void Daemon::showInMenu(const QString &package, bool shown)
{
    call(u"ShowInMenu"_s, {package, shown});
}

void Daemon::stop(const QString &package)
{
    call(u"Stop"_s, {package}, [this](const QDBusMessage &) { measureApps(); });
}

void Daemon::clearData(const QString &package)
{
    call(u"ClearData"_s, {package});
}

void Daemon::uninstall(const QString &package)
{
    call(u"Uninstall"_s, {package});
}
