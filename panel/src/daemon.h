// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <QDBusPendingCall>
#include <QElapsedTimer>
#include <QObject>
#include <QStringList>
#include <QThread>
#include <QVariantMap>
#include <QWindow>
#include <QtQmlIntegration>
#include <functional>

class QDBusMessage;

/// The daemon as QML sees it. Changes go to the daemon, and it answers with what is now true.
class Daemon : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(State state READ state NOTIFY stateChanged)
    /// Values by name, for example "devices.camera".
    Q_PROPERTY(QVariantMap settings READ settings NOTIFY settingsChanged)
    /// Names of settings that are part of this computer's configuration, so they can't be changed here.
    Q_PROPERTY(QStringList fixed READ fixed NOTIFY settingsChanged)
    /// Installed apps by package name.
    Q_PROPERTY(QVariantMap apps READ apps NOTIFY appsChanged)
    /// "missing" if it was never downloaded, "downloading", "stopped", "starting" or "running".
    Q_PROPERTY(QString android READ android NOTIFY statusChanged)
    /// What is wrong, for people, or empty.
    Q_PROPERTY(QString problem READ problem NOTIFY statusChanged)
    /// Which Waydroid Android comes from, "apklander" or "original". Empty if there is no Android yet.
    Q_PROPERTY(QString waydroid READ waydroid NOTIFY statusChanged)
    /// Whether there is a newer release of APKLander's version, which `changeWaydroid` gets.
    Q_PROPERTY(bool hasOldFixes READ hasOldFixes NOTIFY statusChanged)
    /// What is being downloaded or replaced, until the new Android runs: "android", "google-play", "waydroid" or empty.
    Q_PROPERTY(QString changing READ changing NOTIFY statusChanged)
    /// Why the first download of Android failed, or empty.
    Q_PROPERTY(QString downloadProblem READ downloadProblem NOTIFY statusChanged)
    Q_PROPERTY(int cores READ cores CONSTANT)
    /// Whether this computer can run on a battery.
    Q_PROPERTY(bool hasBattery READ hasBattery CONSTANT)
    /// What Android uses of the computer, as of the last measure(): "allowed" and "busy" are numbers of cores,
    /// "memory" and "swap" are bytes, and "asleep" is true if it's frozen. Empty if it isn't running. "busy" is
    /// missing until the second measurement.
    Q_PROPERTY(QVariantMap usage READ usage NOTIFY usageChanged)
    /// The running apps as of the last measureApps(), with "package", "name", "system", "used", "memory" and "swap". The
    /// largest come first, but they keep their places until an app starts or ends.
    Q_PROPERTY(QVariantList running READ running NOTIFY runningChanged)
    /// What can be turned off, as of the last loadPackages(), with "package", "name", "group", "system" and "enabled".
    Q_PROPERTY(QVariantList packages READ packages NOTIFY packagesChanged)
    /// What APKLander can download by itself, like "aurora-store", and whether it's "missing", "adding", "installed",
    /// "removing" or "unknown".
    Q_PROPERTY(QVariantMap extras READ extras NOTIFY extrasChanged)
    /// The number that Google knows this Android by, or empty.
    Q_PROPERTY(QString googleId READ googleId NOTIFY googleIdChanged)
    /// How much of the downloads for them has arrived, from 0 to 1. "android" is the first download of Android itself,
    /// and "waydroid" the one for changing to the other Waydroid.
    Q_PROPERTY(QVariantMap progress READ progress NOTIFY progressChanged)
    /// How much of Android has arrived, how fast that goes and how long it still takes, for people. Empty if nobody
    /// knows, or if it has all arrived.
    Q_PROPERTY(QString downloadDetails READ downloadDetails NOTIFY progressChanged)

public:
    static const QString NAME;
    static const QString PATH;

    enum State { Connecting, Running, Stopped };
    Q_ENUM(State)

    explicit Daemon(QObject *parent = nullptr);

    State state() const { return m_state; }
    QVariantMap settings() const { return m_settings; }
    QVariantMap apps() const { return m_apps; }
    QStringList fixed() const { return m_fixed; }
    QString android() const { return m_android; }
    QString problem() const { return m_problem; }
    QString waydroid() const { return m_waydroid; }
    bool hasOldFixes() const { return m_hasOldFixes; }
    QString changing() const { return m_changing; }
    QString downloadProblem() const { return m_downloadProblem; }
    static int cores() { return QThread::idealThreadCount(); }
    static bool hasBattery();
    QVariantMap usage() const { return m_usage; }
    QVariantList running() const { return m_running; }
    QVariantList packages() const { return m_packages; }
    QVariantMap extras() const { return m_extras; }
    QString googleId() const { return m_googleId; }
    QVariantMap progress() const { return m_progress; }
    QString downloadDetails() const { return m_downloadDetails; }

    using Handler = std::function<void(const QDBusMessage &)>;
    using ErrorHandler = std::function<void(const QString &)>;

    /// Calls a method that has no time limit, without knowing whether the daemon runs. The context's end ends the wait.
    static void ask(const QString &method, const QVariantList &arguments, QObject *context, const Handler &onReply,
                    const ErrorHandler &onError);

    /// Asks the daemon for everything. The desktop starts it for this if it isn't running.
    Q_INVOKABLE void load();
    Q_INVOKABLE void startAndroid();
    /// The first download of Android, on request with Google Play. The other argument is like `waydroid`.
    Q_INVOKABLE void download(bool google, const QString &waydroid);
    /// Replaces Android with that of the other Waydroid, or of the newest release. They are called like in `waydroid`.
    Q_INVOKABLE void changeWaydroid(const QString &name);
    /// Lets Android sleep now, or also moves its memory to swap.
    Q_INVOKABLE void sleep();
    Q_INVOKABLE void hibernate();
    Q_INVOKABLE void stopAndroid();
    Q_INVOKABLE void measure();
    Q_INVOKABLE void measureApps();
    Q_INVOKABLE void loadPackages();
    Q_INVOKABLE void setEnabled(const QStringList &packages, bool enabled);
    /// Ends the apps that have no window and play nothing.
    Q_INVOKABLE void stopUnused();
    Q_INVOKABLE void set(const QString &key, const QVariant &value);
    /// The window is the one that was clicked, which allows the app to come to the front.
    Q_INVOKABLE void open(const QString &package, QWindow *window);
    Q_INVOKABLE void showInMenu(const QString &package, bool shown);
    Q_INVOKABLE void stop(const QString &package);
    Q_INVOKABLE void clearData(const QString &package);
    Q_INVOKABLE void uninstall(const QString &package);
    /// Downloads and installs one of the extras, or its update.
    Q_INVOKABLE void add(const QString &extra);
    Q_INVOKABLE void remove(const QString &extra);
    /// Sets `googleId` if Android has one.
    Q_INVOKABLE void askGoogleId();
    Q_INVOKABLE void copy(const QString &text);

Q_SIGNALS:
    void stateChanged();
    void settingsChanged();
    void appsChanged();
    void statusChanged();
    void usageChanged();
    void runningChanged();
    void packagesChanged();
    void endedUnused(int count);
    void extrasChanged();
    void googleIdChanged();
    void progressChanged();
    /// The newest version of an extra is installed now.
    void added(const QString &extra);
    void failed(const QString &message);

private Q_SLOTS:
    void loadSettings();
    void loadApps();
    void loadStatus();
    void loadExtras();
    void setProgress(const QString &name, uint percent);
    void setDownload(qulonglong done, qulonglong total, qulonglong perSecond);

private:
    void call(const QString &method, const QVariantList &arguments, const Handler &onReply = {});
    void setState(State state);

    State m_state = Connecting;
    QVariantMap m_settings;
    QStringList m_fixed;
    QVariantMap m_apps;
    QString m_android;
    QString m_problem;
    QString m_waydroid;
    bool m_hasOldFixes = false;
    QString m_changing;
    QString m_downloadProblem;
    QVariantMap m_extras;
    QString m_googleId;
    QVariantMap m_progress;
    QString m_downloadDetails;
    QVariantMap m_usage;
    QVariantList m_running;
    QVariantList m_packages;
    /// Computing time that Android had used at the last measurement, in microseconds, and when that was.
    qulonglong m_cpuUsed = 0;
    QElapsedTimer m_cpuMeasured;
};
