// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <QAbstractListModel>
#include <QSortFilterProxyModel>
#include <QStringListModel>
#include <QtQmlIntegration>

/// Installed apps. Rows stay in place when only their details change, so the list doesn't jump.
class AppRows : public QAbstractListModel
{
    Q_OBJECT

public:
    enum Role { Package = Qt::UserRole, Name, Icon, System, Open, Used, Memory, Swap, Group, Enabled };

    using QAbstractListModel::QAbstractListModel;
    void update(const QVariantList &apps);
    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role) const override;
    QHash<int, QByteArray> roleNames() const override;

private:
    QList<QVariantMap> m_apps;
};

/// A list that can be searched.
class SearchList : public QSortFilterProxyModel
{
    Q_OBJECT
    Q_PROPERTY(QString search READ search WRITE setSearch NOTIFY searchChanged)

public:
    explicit SearchList(QObject *parent = nullptr);
    QString search() const { return m_search; }
    void setSearch(const QString &search);

Q_SIGNALS:
    void searchChanged();

private:
    QString m_search;
};

/// Apps the user installed come first, then those that belong to Android.
class AppList : public SearchList
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QVariantMap apps WRITE setApps)

public:
    explicit AppList(QObject *parent = nullptr);
    void setApps(const QVariantMap &apps) { m_rows.update(apps.values()); }

protected:
    bool lessThan(const QModelIndex &left, const QModelIndex &right) const override;

private:
    AppRows m_rows;
};

/// Apps in the order they come in.
class MemoryList : public AppRows
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QVariantList apps WRITE update)
};

/// What can be turned off, by group. Apps that belong to no group only appear once they are off.
class PackageList : public SearchList
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QVariantList packages WRITE setPackages)
    /// Has only the apps that are missing otherwise.
    Q_PROPERTY(bool missing WRITE setMissing)

public:
    explicit PackageList(QObject *parent = nullptr);
    void setPackages(const QVariantList &packages);
    void setMissing(bool missing);

protected:
    bool filterAcceptsRow(int row, const QModelIndex &parent) const override;
    bool lessThan(const QModelIndex &left, const QModelIndex &right) const override;

private:
    AppRows m_rows;
    bool m_missing = false;
};

class TimeZoneList : public SearchList
{
    Q_OBJECT
    QML_ELEMENT

public:
    explicit TimeZoneList(QObject *parent = nullptr);

private:
    QStringListModel m_names;
};
