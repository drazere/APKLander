// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <QObject>

class QDBusVariant;

/// Switches between light and dark with the desktop. Qt itself only does that on some desktops.
class Colors : public QObject
{
    Q_OBJECT

public:
    explicit Colors(QObject *parent);

private Q_SLOTS:
    void settingChanged(const QString &space, const QString &key, const QDBusVariant &value);
};
