// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include "daemon.h"

#include <QObject>
#include <QUrl>
#include <QtQmlIntegration>

/// A file with an Android app, which can be looked at and installed.
class AppFile : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QUrl source READ source WRITE setSource NOTIFY sourceChanged REQUIRED)
    Q_PROPERTY(State state READ state NOTIFY changed)
    /// What went wrong, for people.
    Q_PROPERTY(QString error READ error NOTIFY changed)
    /// What the file contains. Empty until the state is Ready.
    Q_PROPERTY(QString packageName READ packageName NOTIFY changed)
    Q_PROPERTY(QString name READ name NOTIFY changed)
    Q_PROPERTY(QString version READ version NOTIFY changed)
    Q_PROPERTY(QUrl icon READ icon NOTIFY changed)
    /// It only has code for ARM processors.
    Q_PROPERTY(bool arm READ isArm NOTIFY changed)
    /// "no", or whether an "older", the "same" or a "newer" version is installed.
    Q_PROPERTY(QString installed READ installed NOTIFY changed)
    /// From 0 to 1. At 1, Android has all files and still has to set the app up.
    Q_PROPERTY(qreal progress READ progress NOTIFY progressChanged)

public:
    enum State { Reading, Ready, Installing, Done, Failed };
    Q_ENUM(State)

    explicit AppFile(QObject *parent = nullptr);

    QUrl source() const { return m_source; }
    void setSource(const QUrl &source);
    State state() const { return m_state; }
    QString error() const { return m_error; }
    QString packageName() const { return m_content.value(QStringLiteral("package")).toString(); }
    QString name() const { return m_content.value(QStringLiteral("name")).toString(); }
    QString version() const { return m_content.value(QStringLiteral("version")).toString(); }
    QUrl icon() const { return m_icon; }
    bool isArm() const { return m_content.value(QStringLiteral("arm")).toBool(); }
    QString installed() const { return m_content.value(QStringLiteral("installed")).toString(); }
    qreal progress() const { return m_progress; }

    Q_INVOKABLE void read();
    Q_INVOKABLE void install();

Q_SIGNALS:
    void sourceChanged();
    void changed();
    void progressChanged();

private Q_SLOTS:
    void setProgress(const QString &package, uint percent);

private:
    void setState(State state, const QString &error = {});
    void ask(const QString &method, State success);

    QUrl m_source;
    State m_state = Reading;
    QString m_error;
    QVariantMap m_content;
    QUrl m_icon;
    qreal m_progress = 0;
};
