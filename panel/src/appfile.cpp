// SPDX-License-Identifier: GPL-3.0-or-later
#include "appfile.h"

#include <QDBusArgument>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QPointer>

using namespace Qt::StringLiterals;

AppFile::AppFile(QObject *parent)
    : QObject(parent)
{
    QDBusConnection::sessionBus().connect(Daemon::NAME, Daemon::PATH, Daemon::NAME, u"InstallProgress"_s, this,
                                          SLOT(setProgress(QString, uint)));
}

void AppFile::setSource(const QUrl &source)
{
    if (m_source != source) {
        m_source = source;
        Q_EMIT sourceChanged();
        read();
    }
}

void AppFile::setState(State state, const QString &error)
{
    m_state = state;
    m_error = error;
    Q_EMIT changed();
}

void AppFile::setProgress(const QString &package, uint percent)
{
    if (m_state == Installing && package == packageName()) {
        m_progress = percent / 100.0;
        Q_EMIT progressChanged();
    }
}

void AppFile::read()
{
    setState(Reading);
    ask(u"DescribeFile"_s, Ready);
}

void AppFile::install()
{
    m_progress = 0;
    Q_EMIT progressChanged();
    setState(Installing);
    ask(u"Install"_s, Done);
}

void AppFile::ask(const QString &method, State success)
{
    if (!m_source.isLocalFile()) {
        return setState(Failed, tr("Only files on this computer can be installed"));
    }
    // The page can be closed while Android is still busy.
    const QPointer self(this);
    Daemon::ask(
        method, {m_source.toLocalFile()}, this,
        [self, success](const QDBusMessage &reply) {
            if (!self) {
                return;
            }
            // After installing, this still says what was there before, which decides on the words that are used.
            if (success == Ready) {
                self->m_content = qdbus_cast<QVariantMap>(reply.arguments().value(0));
                const auto icon = self->m_content.take(u"icon"_s).toByteArray();
                self->m_icon = icon.isEmpty() ? QUrl() : QUrl(u"data:image/png;base64,"_s + QString::fromLatin1(icon.toBase64()));
            }
            self->setState(success);
        },
        [self](const QString &error) {
            if (self) {
                self->setState(Failed, error);
            }
        });
}
