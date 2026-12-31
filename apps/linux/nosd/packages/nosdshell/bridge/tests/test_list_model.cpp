#include "list_model.hpp"

#include <QAbstractItemModelTester>
#include <QSignalSpy>
#include <QTest>

namespace {

QVariantMap makeRow(const QString &key, const QVariantMap &extra = {})
{
    QVariantMap row = extra;
    row.insert(QStringLiteral("key"), key);
    return row;
}

QStringList rowKeys(const NosdListModel &model)
{
    QStringList keys;
    for (int i = 0; i < model.rowCount(); ++i)
        keys.append(model.get(i).value(QStringLiteral("key")).toString());
    return keys;
}

QVariantMap op(const QString &kind, const QString &key, const QVariantMap &extra = {})
{
    QVariantMap map = extra;
    map.insert(QStringLiteral("op"), kind);
    if (!key.isNull())
        map.insert(QStringLiteral("key"), key);
    return map;
}

QVariantMap upsertOp(const QString &key, const QVariantMap &row, const QVariant &index = QVariant())
{
    QVariantMap map = op(QStringLiteral("upsert"), key);
    map.insert(QStringLiteral("row"), row);
    if (index.isValid())
        map.insert(QStringLiteral("index"), index);
    return map;
}

} // namespace

class TestListModel : public QObject
{
    Q_OBJECT
private slots:
    void snapshotAndRoles();
    void upsertInsertUpdateAndMove();
    void removeOps();
    void moveOps();
    void patchOps();
    void resetAndMalformedOps();
};

void TestListModel::snapshotAndRoles()
{
    NosdListModel model;
    QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
    QSignalSpy resetSpy(&model, &QAbstractItemModel::modelReset);
    QSignalSpy countSpy(&model, &NosdListModel::countChanged);

    const QVariantList rows{
        makeRow(QStringLiteral("a"),
                {{QStringLiteral("ssid"), QStringLiteral("net-a")},
                 {QStringLiteral("signal"), 42},
                 {QStringLiteral("online"), true}}),
        makeRow(QStringLiteral("b"),
                {{QStringLiteral("ssid"), QStringLiteral("net-b")},
                 {QStringLiteral("signal"), 7},
                 {QStringLiteral("online"), false}}),
    };
    model.applySnapshotRows(rows);

    QCOMPARE(resetSpy.count(), 1);
    QCOMPARE(countSpy.count(), 1);
    QCOMPARE(model.rowCount(), 2);

    const auto roles = model.roleNames();
    for (const char *name : {"key", "rowData", "ssid", "signal", "online"})
        QVERIFY(roles.values().contains(QByteArray(name)));

    const int ssidRole = roles.key(QByteArrayLiteral("ssid"));
    const int signalRole = roles.key(QByteArrayLiteral("signal"));
    QVERIFY(ssidRole > 0);
    QCOMPARE(model.data(model.index(0), NosdListModel::KeyRole).toString(), QStringLiteral("a"));
    QCOMPARE(model.data(model.index(0), ssidRole).toString(), QStringLiteral("net-a"));
    QCOMPARE(model.data(model.index(0), signalRole).toInt(), 42);
    const QVariantMap row0 =
        model.data(model.index(0), NosdListModel::RowDataRole).toMap();
    QCOMPARE(row0.value(QStringLiteral("ssid")).toString(), QStringLiteral("net-a"));
    QVERIFY(row0.value(QStringLiteral("online")).toBool());

    QCOMPARE(model.get(0).value(QStringLiteral("key")).toString(), QStringLiteral("a"));
    QCOMPARE(model.get(1).value(QStringLiteral("ssid")).toString(), QStringLiteral("net-b"));
    QCOMPARE(model.getByKey(QStringLiteral("b")).value(QStringLiteral("ssid")).toString(),
             QStringLiteral("net-b"));
    QVERIFY(model.getByKey(QStringLiteral("missing")).isEmpty());
    QCOMPARE(model.indexOfKey(QStringLiteral("a")), 0);
    QCOMPARE(model.indexOfKey(QStringLiteral("b")), 1);
    QCOMPARE(model.indexOfKey(QStringLiteral("missing")), -1);
    QVERIFY(model.get(9).isEmpty());
    QVERIFY(model.get(-1).isEmpty());

    const QVariantMap rowC = makeRow(
        QStringLiteral("c"),
        {{QStringLiteral("ssid"), QStringLiteral("net-c")}, {QStringLiteral("extra"), 99}});
    model.applySnapshotRows(QVariantList{rowC});
    QCOMPARE(resetSpy.count(), 2);
    QCOMPARE(model.rowCount(), 1);
    QCOMPARE(countSpy.count(), 2);
    QVERIFY(model.roleNames().values().contains(QByteArrayLiteral("extra")));
    QCOMPARE(model.data(model.index(0), model.roleNames().key(QByteArrayLiteral("extra"))).toInt(), 99);

    model.applySnapshotRows(QVariantList{
        makeRow(QStringLiteral("x"), {{QStringLiteral("v"), 1}}),
        makeRow(QStringLiteral("y"), {{QStringLiteral("v"), 2}}),
        makeRow(QStringLiteral("x"), {{QStringLiteral("v"), 3}}),
    });
    QCOMPARE(model.rowCount(), 2);
    QCOMPARE(rowKeys(model), (QStringList{QStringLiteral("x"), QStringLiteral("y")}));
    QCOMPARE(model.getByKey(QStringLiteral("x")).value(QStringLiteral("v")).toInt(), 3);
}

void TestListModel::upsertInsertUpdateAndMove()
{
    NosdListModel model;
    QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
    model.applySnapshotRows(QVariantList{
        makeRow(QStringLiteral("a"), {{QStringLiteral("ssid"), QStringLiteral("net-a")}}),
        makeRow(QStringLiteral("b"), {{QStringLiteral("ssid"), QStringLiteral("net-b")}}),
    });

    QSignalSpy insertSpy(&model, &QAbstractItemModel::rowsInserted);
    QSignalSpy removeSpy(&model, &QAbstractItemModel::rowsRemoved);
    QSignalSpy moveSpy(&model, &QAbstractItemModel::rowsMoved);
    QSignalSpy changeSpy(&model, &QAbstractItemModel::dataChanged);
    QSignalSpy resetSpy(&model, &QAbstractItemModel::modelReset);
    QSignalSpy countSpy(&model, &NosdListModel::countChanged);

    model.applyOps(QVariantList{upsertOp(
        QStringLiteral("c"),
        makeRow(QStringLiteral("c"),
                {{QStringLiteral("ssid"), QStringLiteral("net-c")}, {QStringLiteral("v"), 1}}))});
    QCOMPARE(insertSpy.count(), 1);
    QCOMPARE(insertSpy.last().at(1).toInt(), 2);
    QCOMPARE(insertSpy.last().at(2).toInt(), 2);
    QCOMPARE(model.rowCount(), 3);
    QCOMPARE(countSpy.count(), 1);
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("a"), QStringLiteral("b"), QStringLiteral("c")}));
    QVERIFY(model.roleNames().values().contains(QByteArrayLiteral("v")));
    QCOMPARE(model.get(2).value(QStringLiteral("v")).toInt(), 1);

    model.applyOps(QVariantList{upsertOp(
        QStringLiteral("d"),
        makeRow(QStringLiteral("d"), {{QStringLiteral("ssid"), QStringLiteral("net-d")}}), 1)});
    QCOMPARE(insertSpy.count(), 2);
    QCOMPARE(insertSpy.last().at(1).toInt(), 1);
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("a"), QStringLiteral("d"), QStringLiteral("b"),
                          QStringLiteral("c")}));
    QCOMPARE(model.indexOfKey(QStringLiteral("d")), 1);
    QCOMPARE(model.indexOfKey(QStringLiteral("c")), 3);

    changeSpy.clear();
    const int bIdx = model.indexOfKey(QStringLiteral("b"));
    model.applyOps(QVariantList{upsertOp(
        QStringLiteral("b"),
        makeRow(QStringLiteral("b"),
                {{QStringLiteral("ssid"), QStringLiteral("net-b2")}, {QStringLiteral("v"), 2}}))});
    QCOMPARE(changeSpy.count(), 1);
    QCOMPARE(changeSpy.last().at(0).toModelIndex().row(), bIdx);
    QCOMPARE(changeSpy.last().at(1).toModelIndex().row(), bIdx);
    const QList<int> changedRoles = qvariant_cast<QList<int>>(changeSpy.last().at(2));
    QVERIFY(changedRoles.contains(NosdListModel::RowDataRole));
    QVERIFY(changedRoles.contains(model.roleNames().key(QByteArrayLiteral("ssid"))));
    QVERIFY(changedRoles.contains(model.roleNames().key(QByteArrayLiteral("v"))));
    QCOMPARE(model.get(bIdx).value(QStringLiteral("ssid")).toString(), QStringLiteral("net-b2"));
    QCOMPARE(model.get(bIdx).value(QStringLiteral("v")).toInt(), 2);
    QCOMPARE(insertSpy.count(), 2);
    QCOMPARE(removeSpy.count(), 0);
    QCOMPARE(moveSpy.count(), 0);
    QCOMPARE(resetSpy.count(), 0);

    changeSpy.clear();
    model.applyOps(QVariantList{upsertOp(
        QStringLiteral("b"),
        makeRow(QStringLiteral("b"),
                {{QStringLiteral("ssid"), QStringLiteral("net-b2")}, {QStringLiteral("v"), 2}}))});
    QCOMPARE(changeSpy.count(), 0);

    changeSpy.clear();
    model.applyOps(QVariantList{upsertOp(
        QStringLiteral("a"),
        makeRow(QStringLiteral("a"), {{QStringLiteral("ssid"), QStringLiteral("net-a2")}}), 3)});
    QCOMPARE(changeSpy.count(), 1);
    QCOMPARE(moveSpy.count(), 1);
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("d"), QStringLiteral("b"), QStringLiteral("c"),
                          QStringLiteral("a")}));
    QCOMPARE(model.indexOfKey(QStringLiteral("d")), 0);
    QCOMPARE(model.indexOfKey(QStringLiteral("b")), 1);
    QCOMPARE(model.indexOfKey(QStringLiteral("c")), 2);
    QCOMPARE(model.indexOfKey(QStringLiteral("a")), 3);
    QCOMPARE(model.get(3).value(QStringLiteral("ssid")).toString(), QStringLiteral("net-a2"));

    model.applyOps(QVariantList{upsertOp(
        QStringLiteral("d"),
        makeRow(QStringLiteral("d"), {{QStringLiteral("ssid"), QStringLiteral("net-d")}}), 99)});
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("b"), QStringLiteral("c"), QStringLiteral("a"),
                          QStringLiteral("d")}));
    model.applyOps(QVariantList{upsertOp(
        QStringLiteral("e"),
        makeRow(QStringLiteral("e"), {{QStringLiteral("ssid"), QStringLiteral("net-e")}}), 99)});
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("b"), QStringLiteral("c"), QStringLiteral("a"),
                          QStringLiteral("d"), QStringLiteral("e")}));
    QCOMPARE(model.indexOfKey(QStringLiteral("e")), 4);
}

void TestListModel::removeOps()
{
    NosdListModel model;
    QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
    model.applySnapshotRows(QVariantList{makeRow(QStringLiteral("a")), makeRow(QStringLiteral("b")),
                                         makeRow(QStringLiteral("c"))});

    QSignalSpy removeSpy(&model, &QAbstractItemModel::rowsRemoved);
    QSignalSpy countSpy(&model, &NosdListModel::countChanged);

    model.applyOps(QVariantList{op(QStringLiteral("remove"), QStringLiteral("b"))});
    QCOMPARE(removeSpy.count(), 1);
    QCOMPARE(removeSpy.last().at(1).toInt(), 1);
    QCOMPARE(removeSpy.last().at(2).toInt(), 1);
    QCOMPARE(countSpy.count(), 1);
    QCOMPARE(rowKeys(model), (QStringList{QStringLiteral("a"), QStringLiteral("c")}));
    QCOMPARE(model.indexOfKey(QStringLiteral("a")), 0);
    QCOMPARE(model.indexOfKey(QStringLiteral("c")), 1);
    QCOMPARE(model.indexOfKey(QStringLiteral("b")), -1);

    model.applyOps(QVariantList{op(QStringLiteral("remove"), QStringLiteral("b")),
                                op(QStringLiteral("remove"), QStringLiteral("missing"))});
    QCOMPARE(removeSpy.count(), 1);
    QCOMPARE(countSpy.count(), 1);
}

void TestListModel::moveOps()
{
    NosdListModel model;
    QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
    model.applySnapshotRows(QVariantList{makeRow(QStringLiteral("a")), makeRow(QStringLiteral("b")),
                                         makeRow(QStringLiteral("c")), makeRow(QStringLiteral("d"))});

    QSignalSpy moveSpy(&model, &QAbstractItemModel::rowsMoved);

    auto moveOp = [](const QString &key, quint64 index) {
        return op(QStringLiteral("move"), key,
                  {{QStringLiteral("index"), QVariant::fromValue<quint64>(index)}});
    };

    model.applyOps(QVariantList{moveOp(QStringLiteral("a"), 2)});
    QCOMPARE(moveSpy.count(), 1);
    QCOMPARE(moveSpy.last().at(1).toInt(), 0);
    QCOMPARE(moveSpy.last().at(4).toInt(), 3);
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("b"), QStringLiteral("c"), QStringLiteral("a"),
                          QStringLiteral("d")}));

    model.applyOps(QVariantList{moveOp(QStringLiteral("d"), 0)});
    QCOMPARE(moveSpy.count(), 2);
    QCOMPARE(moveSpy.last().at(1).toInt(), 3);
    QCOMPARE(moveSpy.last().at(4).toInt(), 0);
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("d"), QStringLiteral("b"), QStringLiteral("c"),
                          QStringLiteral("a")}));

    model.applyOps(QVariantList{moveOp(QStringLiteral("b"), 0)});
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("b"), QStringLiteral("d"), QStringLiteral("c"),
                          QStringLiteral("a")}));
    QCOMPARE(moveSpy.count(), 3);

    model.applyOps(QVariantList{moveOp(QStringLiteral("b"), 1)});
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("d"), QStringLiteral("b"), QStringLiteral("c"),
                          QStringLiteral("a")}));
    QCOMPARE(moveSpy.count(), 4);

    model.applyOps(QVariantList{moveOp(QStringLiteral("b"), 999)});
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("d"), QStringLiteral("c"), QStringLiteral("a"),
                          QStringLiteral("b")}));
    QCOMPARE(model.indexOfKey(QStringLiteral("d")), 0);
    QCOMPARE(model.indexOfKey(QStringLiteral("c")), 1);
    QCOMPARE(model.indexOfKey(QStringLiteral("a")), 2);
    QCOMPARE(model.indexOfKey(QStringLiteral("b")), 3);
    QCOMPARE(moveSpy.count(), 5);

    model.applyOps(QVariantList{moveOp(QStringLiteral("b"), 3)});
    QCOMPARE(moveSpy.count(), 5);
    model.applyOps(QVariantList{moveOp(QStringLiteral("missing"), 0)});
    QCOMPARE(moveSpy.count(), 5);
    QCOMPARE(rowKeys(model),
             (QStringList{QStringLiteral("d"), QStringLiteral("c"), QStringLiteral("a"),
                          QStringLiteral("b")}));
}

void TestListModel::patchOps()
{
    NosdListModel model;
    QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
    model.applySnapshotRows(QVariantList{
        makeRow(QStringLiteral("a"),
                {{QStringLiteral("ssid"), QStringLiteral("net-a")},
                 {QStringLiteral("signal"), 42},
                 {QStringLiteral("online"), true}}),
        makeRow(QStringLiteral("b"),
                {{QStringLiteral("ssid"), QStringLiteral("net-b")},
                 {QStringLiteral("signal"), 7},
                 {QStringLiteral("online"), false}}),
    });

    QSignalSpy resetSpy(&model, &QAbstractItemModel::modelReset);
    QSignalSpy changeSpy(&model, &QAbstractItemModel::dataChanged);
    QSignalSpy insertSpy(&model, &QAbstractItemModel::rowsInserted);
    QSignalSpy removeSpy(&model, &QAbstractItemModel::rowsRemoved);
    QSignalSpy moveSpy(&model, &QAbstractItemModel::rowsMoved);
    QSignalSpy countSpy(&model, &NosdListModel::countChanged);

    auto patchOp = [](const QString &key, const QVariantMap &fields) {
        return op(QStringLiteral("patch"), key, {{QStringLiteral("fields"), fields}});
    };

    model.applyOps(QVariantList{patchOp(
        QStringLiteral("a"), {{QStringLiteral("ssid"), QStringLiteral("net-a2")},
                              {QStringLiteral("signal"), 42},
                              {QStringLiteral("online"), true}})});
    QCOMPARE(resetSpy.count(), 0);
    QCOMPARE(insertSpy.count(), 0);
    QCOMPARE(removeSpy.count(), 0);
    QCOMPARE(moveSpy.count(), 0);
    QCOMPARE(countSpy.count(), 0);
    QCOMPARE(changeSpy.count(), 1);
    const int ssidRole = model.roleNames().key(QByteArrayLiteral("ssid"));
    const int signalRole = model.roleNames().key(QByteArrayLiteral("signal"));
    const int onlineRole = model.roleNames().key(QByteArrayLiteral("online"));
    const QList<int> changedRoles = qvariant_cast<QList<int>>(changeSpy.last().at(2));
    QVERIFY(changedRoles.contains(NosdListModel::RowDataRole));
    QVERIFY(changedRoles.contains(ssidRole));
    QVERIFY(!changedRoles.contains(signalRole));
    QVERIFY(!changedRoles.contains(onlineRole));
    QCOMPARE(model.get(0).value(QStringLiteral("ssid")).toString(), QStringLiteral("net-a2"));

    changeSpy.clear();
    model.applyOps(QVariantList{patchOp(QStringLiteral("a"),
                                        {{QStringLiteral("ssid"), QStringLiteral("net-a2")}})});
    QCOMPARE(changeSpy.count(), 0);
    QCOMPARE(resetSpy.count(), 0);

    model.applyOps(QVariantList{patchOp(QStringLiteral("missing"),
                                        {{QStringLiteral("ssid"), QStringLiteral("x")}})});
    QCOMPARE(changeSpy.count(), 0);

    const int bIdx = model.indexOfKey(QStringLiteral("b"));
    model.applyOps(QVariantList{op(
        QStringLiteral("patch"), QStringLiteral("b"),
        {{QStringLiteral("row"),
          QVariantMap{{QStringLiteral("online"), true}, {QStringLiteral("rssi"), -50}}}})});
    QCOMPARE(changeSpy.count(), 1);
    QCOMPARE(changeSpy.last().at(0).toModelIndex().row(), bIdx);
    QVERIFY(model.roleNames().values().contains(QByteArrayLiteral("rssi")));
    const int rssiRole = model.roleNames().key(QByteArrayLiteral("rssi"));
    const QList<int> bRoles = qvariant_cast<QList<int>>(changeSpy.last().at(2));
    QVERIFY(bRoles.contains(rssiRole));
    QVERIFY(!bRoles.contains(ssidRole));
    QVERIFY(!bRoles.contains(signalRole));
    QCOMPARE(model.get(bIdx).value(QStringLiteral("online")).toBool(), true);
    QCOMPARE(model.get(bIdx).value(QStringLiteral("rssi")).toInt(), -50);
    QCOMPARE(model.get(bIdx).value(QStringLiteral("ssid")).toString(), QStringLiteral("net-b"));
    QCOMPARE(resetSpy.count(), 0);
}

void TestListModel::resetAndMalformedOps()
{
    NosdListModel model;
    QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
    model.applySnapshotRows(QVariantList{makeRow(QStringLiteral("a")), makeRow(QStringLiteral("b"))});

    QSignalSpy resetSpy(&model, &QAbstractItemModel::modelReset);
    QSignalSpy countSpy(&model, &NosdListModel::countChanged);

    model.applyOps(QVariantList{op(
        QStringLiteral("reset"), QString(),
        {{QStringLiteral("op"), QStringLiteral("reset")},
         {QStringLiteral("rows"),
          QVariantList{makeRow(QStringLiteral("x"), {{QStringLiteral("foo"), 1}}),
                       makeRow(QStringLiteral("y"), {{QStringLiteral("bar"), 2}})}}})});
    QCOMPARE(resetSpy.count(), 1);
    QCOMPARE(countSpy.count(), 0);
    QCOMPARE(rowKeys(model), (QStringList{QStringLiteral("x"), QStringLiteral("y")}));
    QVERIFY(model.roleNames().values().contains(QByteArrayLiteral("foo")));
    QVERIFY(model.roleNames().values().contains(QByteArrayLiteral("bar")));

    model.applyOps(QVariantList{
        op(QStringLiteral("unknown"), QStringLiteral("x")),
        op(QStringLiteral("upsert"), QString(), {{QStringLiteral("key"), 42}}),
        op(QStringLiteral("reset"), QString(),
           {{QStringLiteral("op"), QStringLiteral("reset")},
            {QStringLiteral("rows"),
             QVariantList{QVariantMap{{QStringLiteral("nokey"), 1}},
                          makeRow(QStringLiteral("z"), {{QStringLiteral("foo"), 3}})}}}),
    });
    QCOMPARE(rowKeys(model), QStringList{QStringLiteral("z")});
    QCOMPARE(resetSpy.count(), 2);
    QCOMPARE(countSpy.count(), 1);
}

QTEST_MAIN(TestListModel)
#include "test_list_model.moc"
