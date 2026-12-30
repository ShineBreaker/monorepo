#pragma once

#include <QAbstractListModel>
#include <QHash>
#include <QString>
#include <QVariant>
#include <QVariantList>
#include <QVariantMap>
#include <QVector>

class NosdListModel : public QAbstractListModel
{
    Q_OBJECT
    Q_PROPERTY(int count READ rowCount NOTIFY countChanged)
public:
    enum Roles {
        KeyRole = Qt::UserRole + 1,
        RowDataRole = Qt::UserRole + 2,
    };

    explicit NosdListModel(QObject *parent = nullptr);

    int rowCount(const QModelIndex &parent = QModelIndex()) const override;
    QVariant data(const QModelIndex &index, int role = Qt::DisplayRole) const override;
    QHash<int, QByteArray> roleNames() const override;

    Q_INVOKABLE QVariantMap get(int index) const;
    Q_INVOKABLE QVariantMap getByKey(const QString &key) const;
    Q_INVOKABLE int indexOfKey(const QString &key) const;

    void applySnapshotRows(const QVariantList &rows);
    void applyOps(const QVariantList &ops);

signals:
    void countChanged();

private:
    struct Row {
        QString key;
        QVariantMap fields;
    };

    int ensureFieldRole(const QString &field);
    void registerRowFields(const QVariantMap &fields);
    void resetRows(const QVector<Row> &rows);
    void moveRow(int from, int dest);
    void updateRow(int idx, const QVariantMap &rowFields);
    void rebuildKeyMapFrom(int start);
    void rebuildKeyMapRange(int from, int to);

    QVector<Row> m_rows;
    QHash<QString, int> m_keyToRow;
    QHash<QString, int> m_fieldRoles;
    QHash<int, QString> m_roleToField;
};
