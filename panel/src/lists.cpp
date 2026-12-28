// SPDX-License-Identifier: GPL-3.0-or-later
#include "lists.h"

#include <QTimeZone>
#include <algorithm>

using namespace Qt::StringLiterals;

void AppRows::update(const QVariantMap &apps)
{
    QList<QVariantMap> rows;
    for (const auto &app : apps) {
        rows.append(app.toMap());
    }
    const auto package = [](const QVariantMap &app) { return app.value(u"package"_s); };
    if (std::ranges::equal(rows, m_apps, {}, package, package)) {
        m_apps = rows;
        if (!rows.isEmpty()) {
            Q_EMIT dataChanged(index(0), index(rows.size() - 1));
        }
        return;
    }
    beginResetModel();
    m_apps = rows;
    endResetModel();
}

int AppRows::rowCount(const QModelIndex &parent) const
{
    return parent.isValid() ? 0 : m_apps.size();
}

QVariant AppRows::data(const QModelIndex &index, int role) const
{
    const auto app = m_apps.value(index.row());
    switch (role) {
    case Package:
        return app.value(u"package"_s);
    case Qt::DisplayRole:
    case Name:
        return app.value(u"name"_s);
    case Icon:
        return app.value(u"icon"_s);
    case System:
        return app.value(u"system"_s);
    case Open:
        return app.value(u"open"_s);
    }
    return {};
}

QHash<int, QByteArray> AppRows::roleNames() const
{
    return {{Package, "packageName"}, {Name, "name"}, {Icon, "iconFile"}, {System, "system"}, {Open, "open"}};
}

SearchList::SearchList(QObject *parent)
    : QSortFilterProxyModel(parent)
{
    setFilterCaseSensitivity(Qt::CaseInsensitive);
    setSortCaseSensitivity(Qt::CaseInsensitive);
    setSortLocaleAware(true);
    sort(0);
}

void SearchList::setSearch(const QString &search)
{
    if (m_search != search) {
        m_search = search;
        setFilterFixedString(search.trimmed());
        Q_EMIT searchChanged();
    }
}

AppList::AppList(QObject *parent)
    : SearchList(parent)
{
    setSourceModel(&m_rows);
}

bool AppList::lessThan(const QModelIndex &left, const QModelIndex &right) const
{
    const bool leftSystem = left.data(AppRows::System).toBool();
    const bool rightSystem = right.data(AppRows::System).toBool();
    return leftSystem == rightSystem ? SearchList::lessThan(left, right) : rightSystem;
}

TimeZoneList::TimeZoneList(QObject *parent)
    : SearchList(parent)
{
    QStringList names;
    for (const auto &id : QTimeZone::availableTimeZoneIds()) {
        // Leaves out names like "UTC+01:00" and "Etc/GMT-1", which Android may not know or which confuse people.
        if (id.contains('/') && !id.startsWith("Etc/") && !id.startsWith("posix/") && !id.startsWith("right/")) {
            names.append(QString::fromLatin1(id));
        }
    }
    names.append(u"UTC"_s);
    m_names.setStringList(names);
    setSourceModel(&m_names);
}
