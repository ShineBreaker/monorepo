#include "list_model.hpp"

#include <QMetaType>

namespace {

bool parseRow(const QVariant &value, QString *key, QVariantMap *fields)
{
    const QVariantMap map = value.toMap();
    const QVariant keyVar = map.value(QStringLiteral("key"));
    if (keyVar.typeId() != QMetaType::QString)
        return false;
    *key = keyVar.toString();
    *fields = map;
    return true;
}

} // namespace

NosdListModel::NosdListModel(QObject *parent)
    : QAbstractListModel(parent)
{
}

int NosdListModel::rowCount(const QModelIndex &parent) const
{
    return parent.isValid() ? 0 : int(m_rows.size());
}

QVariant NosdListModel::data(const QModelIndex &index, int role) const
{
    if (!index.isValid() || index.row() < 0 || index.row() >= m_rows.size())
        return {};
    const Row &row = m_rows.at(index.row());
    if (role == KeyRole)
        return row.key;
    if (role == RowDataRole)
        return row.fields;
    const auto it = m_roleToField.constFind(role);
    if (it != m_roleToField.constEnd())
        return row.fields.value(it.value());
    return {};
}

QHash<int, QByteArray> NosdListModel::roleNames() const
{
    QHash<int, QByteArray> roles;
    roles.insert(KeyRole, QByteArrayLiteral("key"));
    roles.insert(RowDataRole, QByteArrayLiteral("rowData"));
    for (auto it = m_fieldRoles.cbegin(); it != m_fieldRoles.cend(); ++it)
        roles.insert(it.value(), it.key().toUtf8());
    return roles;
}

int NosdListModel::ensureFieldRole(const QString &field)
{
    if (field == QLatin1String("key") || field == QLatin1String("rowData"))
        return -1;
    const auto it = m_fieldRoles.constFind(field);
    if (it != m_fieldRoles.constEnd())
        return it.value();
    const int role = int(Qt::UserRole) + 3 + int(m_roleToField.size());
    m_fieldRoles.insert(field, role);
    m_roleToField.insert(role, field);
    return role;
}

void NosdListModel::registerRowFields(const QVariantMap &fields)
{
    for (auto it = fields.cbegin(); it != fields.cend(); ++it)
        ensureFieldRole(it.key());
}

QVariantMap NosdListModel::get(int index) const
{
    if (index < 0 || index >= m_rows.size())
        return {};
    QVariantMap out = m_rows.at(index).fields;
    if (!out.contains(QStringLiteral("key")))
        out.insert(QStringLiteral("key"), m_rows.at(index).key);
    return out;
}

QVariantMap NosdListModel::getByKey(const QString &key) const
{
    const int idx = m_keyToRow.value(key, -1);
    return idx >= 0 ? get(idx) : QVariantMap();
}

int NosdListModel::indexOfKey(const QString &key) const
{
    return m_keyToRow.value(key, -1);
}

void NosdListModel::resetRows(const QVector<Row> &rows)
{
    const int oldCount = int(m_rows.size());
    beginResetModel();
    m_rows = rows;
    m_keyToRow.clear();
    for (int i = 0; i < m_rows.size(); ++i) {
        m_keyToRow.insert(m_rows.at(i).key, i);
        registerRowFields(m_rows.at(i).fields);
    }
    endResetModel();
    if (int(m_rows.size()) != oldCount)
        emit countChanged();
}

void NosdListModel::applySnapshotRows(const QVariantList &rows)
{
    QVector<Row> next;
    QHash<QString, int> seen;
    for (const QVariant &item : rows) {
        QString key;
        QVariantMap fields;
        if (!parseRow(item, &key, &fields))
            continue;
        const auto it = seen.constFind(key);
        if (it != seen.constEnd()) {
            next[it.value()].fields = fields;
            continue;
        }
        seen.insert(key, int(next.size()));
        next.append(Row{key, fields});
    }
    resetRows(next);
}

void NosdListModel::rebuildKeyMapFrom(int start)
{
    for (int i = qMax(0, start); i < m_rows.size(); ++i)
        m_keyToRow.insert(m_rows.at(i).key, i);
}

void NosdListModel::rebuildKeyMapRange(int from, int to)
{
    for (int i = qMax(0, from); i <= to && i < m_rows.size(); ++i)
        m_keyToRow.insert(m_rows.at(i).key, i);
}

void NosdListModel::moveRow(int from, int dest)
{
    const int n = int(m_rows.size());
    if (from == dest || from < 0 || dest < 0 || from >= n || dest >= n)
        return;
    const int destinationChild = from < dest ? dest + 1 : dest;
    if (!beginMoveRows(QModelIndex(), from, from, QModelIndex(), destinationChild))
        return;
    const Row item = m_rows.takeAt(from);
    m_rows.insert(dest, item);
    rebuildKeyMapRange(qMin(from, dest), qMax(from, dest));
    endMoveRows();
}

void NosdListModel::updateRow(int idx, const QVariantMap &rowFields)
{
    Row &row = m_rows[idx];
    if (row.fields == rowFields)
        return;
    const QVariantMap old = row.fields;
    row.fields = rowFields;

    QList<int> roles;
    roles.append(RowDataRole);
    for (auto it = rowFields.cbegin(); it != rowFields.cend(); ++it) {
        if (!old.contains(it.key()) || old.value(it.key()) != it.value()) {
            const int role = ensureFieldRole(it.key());
            if (role >= 0)
                roles.append(role);
        }
    }
    for (auto it = old.cbegin(); it != old.cend(); ++it) {
        if (!rowFields.contains(it.key())) {
            const int role = ensureFieldRole(it.key());
            if (role >= 0)
                roles.append(role);
        }
    }
    emit dataChanged(index(idx), index(idx), roles);
}

void NosdListModel::applyOps(const QVariantList &ops)
{
    for (const QVariant &item : ops) {
        const QVariantMap op = item.toMap();
        const QString kind = op.value(QStringLiteral("op")).toString();
        if (kind == QLatin1String("reset")) {
            applySnapshotRows(op.value(QStringLiteral("rows")).toList());
            continue;
        }

        const QVariant keyVar = op.value(QStringLiteral("key"));
        if (keyVar.typeId() != QMetaType::QString)
            continue;
        const QString key = keyVar.toString();

        if (kind == QLatin1String("upsert")) {
            const QVariantMap rowFields = op.value(QStringLiteral("row")).toMap();
            const bool hasIndex = op.contains(QStringLiteral("index"))
                && op.value(QStringLiteral("index")).isValid();
            const quint64 target = hasIndex ? op.value(QStringLiteral("index")).toULongLong() : 0;
            const int existing = m_keyToRow.value(key, -1);
            if (existing >= 0) {
                updateRow(existing, rowFields);
                if (hasIndex) {
                    const int n = int(m_rows.size());
                    const int dest = target >= quint64(n) ? n - 1 : int(target);
                    if (dest != existing)
                        moveRow(existing, dest);
                }
            } else {
                const int n = int(m_rows.size());
                const int at = hasIndex ? (target >= quint64(n) ? n : int(target)) : n;
                registerRowFields(rowFields);
                beginInsertRows(QModelIndex(), at, at);
                m_rows.insert(at, Row{key, rowFields});
                m_keyToRow.insert(key, at);
                rebuildKeyMapFrom(at + 1);
                endInsertRows();
                emit countChanged();
            }
        } else if (kind == QLatin1String("remove")) {
            const int idx = m_keyToRow.value(key, -1);
            if (idx < 0)
                continue;
            beginRemoveRows(QModelIndex(), idx, idx);
            m_rows.removeAt(idx);
            m_keyToRow.remove(key);
            rebuildKeyMapFrom(idx);
            endRemoveRows();
            emit countChanged();
        } else if (kind == QLatin1String("move")) {
            const int idx = m_keyToRow.value(key, -1);
            if (idx < 0)
                continue;
            const int n = int(m_rows.size());
            const quint64 target = op.value(QStringLiteral("index")).toULongLong();
            const int dest = target >= quint64(n) ? n - 1 : int(target);
            if (dest != idx)
                moveRow(idx, dest);
        } else if (kind == QLatin1String("patch")) {
            const int idx = m_keyToRow.value(key, -1);
            if (idx < 0)
                continue;
            QVariantMap fields = op.value(QStringLiteral("fields")).toMap();
            if (fields.isEmpty() && op.contains(QStringLiteral("row")))
                fields = op.value(QStringLiteral("row")).toMap();
            if (fields.isEmpty())
                continue;
            QVariantMap merged = m_rows.at(idx).fields;
            for (auto it = fields.cbegin(); it != fields.cend(); ++it) {
                if (!merged.contains(it.key()) || merged.value(it.key()) != it.value())
                    merged.insert(it.key(), it.value());
            }
            updateRow(idx, merged);
        }
    }
}
