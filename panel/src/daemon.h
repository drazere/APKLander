// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <QDBusPendingCall>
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
    /// "stopped", "starting" or "running".
    Q_PROPERTY(QString android READ android NOTIFY statusChanged)
    /// What is wrong, for people, or empty.
    Q_PROPERTY(QString problem READ problem NOTIFY statusChanged)
    Q_PROPERTY(int cores READ cores CONSTANT)

public:
    enum State { Connecting, Running, Stopped };
    Q_ENUM(State)

    explicit Daemon(QObject *parent = nullptr);

    State state() const { return m_state; }
    QVariantMap settings() const { return m_settings; }
    QVariantMap apps() const { return m_apps; }
    QStringList fixed() const { return m_fixed; }
    QString android() const { return m_android; }
    QString problem() const { return m_problem; }
    static int cores() { return QThread::idealThreadCount(); }

    /// Asks the daemon for everything. The desktop starts it for this if it isn't running.
    Q_INVOKABLE void load();
    Q_INVOKABLE void startAndroid();
    Q_INVOKABLE void set(const QString &key, const QVariant &value);
    /// The window is the one that was clicked, which allows the app to come to the front.
    Q_INVOKABLE void open(const QString &package, QWindow *window);
    Q_INVOKABLE void showInMenu(const QString &package, bool shown);
    Q_INVOKABLE void stop(const QString &package);
    Q_INVOKABLE void clearData(const QString &package);
    Q_INVOKABLE void uninstall(const QString &package);

Q_SIGNALS:
    void stateChanged();
    void settingsChanged();
    void appsChanged();
    void statusChanged();
    void failed(const QString &message);

private Q_SLOTS:
    void loadSettings();
    void loadApps();
    void loadStatus();

private:
    using Handler = std::function<void(const QDBusMessage &)>;

    void call(const QString &method, const QVariantList &arguments, const Handler &onReply = {});
    void setState(State state);

    State m_state = Connecting;
    QVariantMap m_settings;
    QStringList m_fixed;
    QVariantMap m_apps;
    QString m_android;
    QString m_problem;
};
