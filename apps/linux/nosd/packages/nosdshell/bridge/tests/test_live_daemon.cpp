#include "domain_object.hpp"
#include "list_model.hpp"
#include "nosd_core.hpp"
#include "ring_series.hpp"
#include "subscription.hpp"

#include <QCoreApplication>
#include <QDir>
#include <QElapsedTimer>
#include <QEventLoop>
#include <QFile>
#include <QFileInfo>
#include <QMetaType>
#include <QProcess>
#include <QSignalSpy>
#include <QTest>
#include <QTimer>
#include <QTemporaryDir>

#include <cstring>
#include <utility>

namespace {

struct CallResult {
    bool replied = false;
    bool ok = false;
    QVariant result;
    QString error;
};

CallResult callSync(NosdCore &core, const QString &method, const QVariantMap &args = {},
                    int timeoutMs = 5000)
{
    CallResult out;
    QEventLoop loop;
    QTimer timer;
    timer.setSingleShot(true);
    QObject::connect(&timer, &QTimer::timeout, &loop, &QEventLoop::quit);
    quint64 callId = 0;
    const QMetaObject::Connection conn = QObject::connect(
        &core, &NosdCore::callReplied, &loop,
        [&](quint64 id, bool ok, const QVariant &result, const QString &error) {
            if (callId != 0 && id != callId)
                return;
            out.replied = true;
            out.ok = ok;
            out.result = result;
            out.error = error;
            loop.quit();
        });
    callId = core.call(method, args);
    if (!out.replied) {
        timer.start(timeoutMs);
        loop.exec();
    }
    QObject::disconnect(conn);
    if (!out.replied)
        out.error = QStringLiteral("timeout");
    return out;
}

QString findDaemonBinary(QString *searched = nullptr)
{
    const QString envPath = qEnvironmentVariable("NOSD_DAEMON_BIN");
    if (!envPath.isEmpty() && QFileInfo(envPath).isExecutable())
        return envPath;

    const QString sourceDir = QStringLiteral(NOSD_BRIDGE_SOURCE_DIR);
    const QStringList candidates{
        sourceDir + QStringLiteral("/../rust/target/release/nosd-daemon"),
        sourceDir + QStringLiteral("/../rust/target/debug/nosd-daemon"),
    };
    for (const QString &candidate : candidates) {
        const QFileInfo info(candidate);
        if (info.exists() && info.isFile() && info.isExecutable())
            return info.canonicalFilePath();
    }
    if (searched)
        *searched = envPath + QStringLiteral(" | ") + candidates.join(QStringLiteral(" | "));
    return {};
}

class LiveDaemon
{
public:
    LiveDaemon(QString binary, QString socketPath)
        : m_binary(std::move(binary))
        , m_socketPath(std::move(socketPath))
    {
    }

    ~LiveDaemon() { stop(); }

    bool start(QString *errorOut = nullptr)
    {
        m_process.setProgram(m_binary);
        m_process.setArguments(QStringList{QStringLiteral("daemon"),
                                           QStringLiteral("--socket"),
                                           m_socketPath,
                                           QStringLiteral("--debug-rpc")});
        m_process.setProcessChannelMode(QProcess::MergedChannels);
        m_process.start();
        if (!m_process.waitForStarted(3000)) {
            if (errorOut)
                *errorOut = QStringLiteral("daemon failed to start: %1 %2")
                                .arg(m_process.errorString(),
                                     QString::fromUtf8(m_process.readAll()));
            return false;
        }
        QElapsedTimer timer;
        timer.start();
        while (!QFileInfo::exists(m_socketPath) && timer.elapsed() < 3000)
            QTest::qWait(10);
        if (!QFileInfo::exists(m_socketPath)) {
            if (errorOut)
                *errorOut = QStringLiteral("daemon socket not created: %1")
                                .arg(QString::fromUtf8(m_process.readAll()));
            stop();
            return false;
        }
        return true;
    }

    qint64 pid() const { return m_process.processId(); }
    bool isRunning() const { return m_process.state() != QProcess::NotRunning; }
    QProcess &process() { return m_process; }

    void stop()
    {
        if (m_process.state() != QProcess::NotRunning) {
            m_process.terminate();
            if (!m_process.waitForFinished(2000)) {
                m_process.kill();
                m_process.waitForFinished(1000);
            }
        }
        QFile::remove(m_socketPath);
    }

private:
    QString m_binary;
    QString m_socketPath;
    QProcess m_process;
};

QByteArray packedFloats(const QList<float> &values)
{
    QByteArray bytes;
    bytes.resize(int(values.size()) * 4);
    for (int i = 0; i < values.size(); ++i) {
        quint32 bits = 0;
        const float f = values.at(i);
        std::memcpy(&bits, &f, sizeof bits);
        for (int j = 0; j < 4; ++j)
            bytes[i * 4 + j] = char((bits >> (8 * j)) & 0xff);
    }
    return bytes;
}

} // namespace

class TestLiveDaemon : public QObject
{
    Q_OBJECT
private slots:
    void initTestCase();
    void handshakeAndCoreRpcs();
    void subscriptionsAndLiveUpdates();

private:
    QString m_daemonBinary;
};

void TestLiveDaemon::initTestCase()
{
    QString searched;
    m_daemonBinary = findDaemonBinary(&searched);
    if (m_daemonBinary.isEmpty())
        QSKIP(qPrintable(QStringLiteral("nosd-daemon binary not found; set NOSD_DAEMON_BIN or build rust target. searched: %1")
                             .arg(searched)));
    QVERIFY2(QFileInfo(m_daemonBinary).isExecutable(),
             qPrintable(QStringLiteral("daemon binary not executable: %1").arg(m_daemonBinary)));
}

void TestLiveDaemon::handshakeAndCoreRpcs()
{
    QTemporaryDir tempDir(QDir::tempPath() + QStringLiteral("/nosd-live-XXXXXX"));
    QVERIFY(tempDir.isValid());
    const QString socketPath = tempDir.filePath(QStringLiteral("daemon.sock"));
    QVERIFY(socketPath.size() < 100);

    {
        LiveDaemon daemon(m_daemonBinary, socketPath);
        QString startError;
        QVERIFY2(daemon.start(&startError), qPrintable(startError));
        const quint64 expectedPid = quint64(daemon.pid());
        QVERIFY(expectedPid > 0);

        NosdCore core;
        QSignalSpy connectedSpy(&core, &NosdCore::connectedChanged);
        QSignalSpy versionSpy(&core, &NosdCore::daemonVersionChanged);
        QSignalSpy capsSpy(&core, &NosdCore::capabilitiesChanged);

        core.setSocketPath(socketPath);
        QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 5000);
        QCOMPARE(core.daemonVersion(), QStringLiteral("0.1.0"));
        bool hasCoreCapability = false;
        for (const QVariant &capability : core.capabilities()) {
            if (capability.toString() == QLatin1String("core"))
                hasCoreCapability = true;
        }
        QVERIFY(hasCoreCapability);
        QVERIFY(connectedSpy.count() >= 1);
        QVERIFY(versionSpy.count() >= 1);
        QVERIFY(capsSpy.count() >= 1);
        QCOMPARE(core.lastError(), QString());
        QVERIFY(core.activeTopics().isEmpty());

        const CallResult ping = callSync(core, QStringLiteral("core.ping"));
        QVERIFY2(ping.replied && ping.ok, qPrintable(ping.error));
        const QVariantMap pingMap = ping.result.toMap();
        QCOMPARE(pingMap.value(QStringLiteral("pong")).toBool(), true);
        QCOMPARE(pingMap.value(QStringLiteral("proto")).toULongLong(), quint64(1));
        QCOMPARE(pingMap.value(QStringLiteral("pid")).toULongLong(), expectedPid);
        QCOMPARE(pingMap.value(QStringLiteral("version")).toString(), QStringLiteral("0.1.0"));

        const CallResult status = callSync(core, QStringLiteral("core.status"));
        QVERIFY2(status.replied && status.ok, qPrintable(status.error));
        const QVariantMap statusMap = status.result.toMap();
        QCOMPARE(statusMap.value(QStringLiteral("pid")).toULongLong(), expectedPid);
        QCOMPARE(statusMap.value(QStringLiteral("version")).toString(), QStringLiteral("0.1.0"));
        QVERIFY(statusMap.value(QStringLiteral("client_count")).toULongLong() >= 1);

        const CallResult topics = callSync(core, QStringLiteral("core.topics"));
        QVERIFY2(topics.replied && topics.ok, qPrintable(topics.error));
        QVERIFY(topics.result.toMap().value(QStringLiteral("active")).toStringList().isEmpty());

        daemon.stop();
        QVERIFY(!daemon.isRunning());
        QVERIFY(!QFile::exists(socketPath));
    }
    QVERIFY(!QFile::exists(socketPath));
}

void TestLiveDaemon::subscriptionsAndLiveUpdates()
{
    QTemporaryDir tempDir(QDir::tempPath() + QStringLiteral("/nosd-live-XXXXXX"));
    QVERIFY(tempDir.isValid());
    const QString socketPath = tempDir.filePath(QStringLiteral("daemon.sock"));
    QVERIFY(socketPath.size() < 100);

    {
        LiveDaemon daemon(m_daemonBinary, socketPath);
        QString startError;
        QVERIFY2(daemon.start(&startError), qPrintable(startError));

        NosdCore core;
        core.setSocketPath(socketPath);
        QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 5000);
        QCOMPARE(core.daemonVersion(), QStringLiteral("0.1.0"));

        auto waitActive = [&core](const QStringList &expected, int timeoutMs) {
            QElapsedTimer timer;
            timer.start();
            QStringList expectedSorted = expected;
            expectedSorted.sort();
            while (timer.elapsed() < timeoutMs) {
                const CallResult r = callSync(core, QStringLiteral("core.topics"));
                if (r.replied && r.ok) {
                    QStringList active =
                        r.result.toMap().value(QStringLiteral("active")).toStringList();
                    active.sort();
                    if (active == expectedSorted)
                        return true;
                }
                QTest::qWait(20);
            }
            return false;
        };

        NosdTopicState *wifi = core.topic(QStringLiteral("live.wifi"));
        QVERIFY(wifi);
        NosdListModel *list = wifi->list();

        {
            NosdSubscription sub;
            sub.setCore(&core);
            sub.setTopics(QStringList{QStringLiteral("live.wifi")});
            QVERIFY2(waitActive(QStringList{QStringLiteral("live.wifi")}, 3000),
                     "daemon active topics did not include live.wifi");
            QVERIFY(core.activeTopics().contains(QStringLiteral("live.wifi")));

            const QVariantMap rowA{{QStringLiteral("key"), QStringLiteral("a")},
                                   {QStringLiteral("name"), QStringLiteral("Alpha")},
                                   {QStringLiteral("v"), 1}};
            const QVariantMap rowB{{QStringLiteral("key"), QStringLiteral("b")},
                                   {QStringLiteral("name"), QStringLiteral("Beta")},
                                   {QStringLiteral("v"), 2}};
            const QVariantMap snapshotState{
                {QStringLiteral("ssid"), QStringLiteral("live-net")},
                {QStringLiteral("online"), true},
                {QStringLiteral("signal"), 88},
                {QStringLiteral("rows"), QVariantList{rowA, rowB}},
                {QStringLiteral("bars"), packedFloats({0.25f, 0.5f, 0.75f})},
                {QStringLiteral("samples"), QVariantList{1.5, -2.0, 4.5}},
            };
            const CallResult snapshot = callSync(
                core, QStringLiteral("debug.publish_snapshot"),
                QVariantMap{{QStringLiteral("topic"), QStringLiteral("live.wifi")},
                            {QStringLiteral("rev"), QVariant::fromValue<quint64>(1)},
                            {QStringLiteral("state"), snapshotState}});
            QVERIFY2(snapshot.replied && snapshot.ok, qPrintable(snapshot.error));
            QCOMPARE(snapshot.result.toMap().value(QStringLiteral("published")).toBool(), true);

            QTRY_VERIFY_WITH_TIMEOUT(wifi->ready() && wifi->rev() == 1, 3000);
            QCOMPARE(wifi->data()->value(QStringLiteral("ssid")).toString(),
                     QStringLiteral("live-net"));
            QCOMPARE(wifi->data()->value(QStringLiteral("online")).toBool(), true);
            QCOMPARE(wifi->data()->value(QStringLiteral("signal")).toInt(), 88);
            QCOMPARE(list->rowCount(), 2);
            QCOMPARE(list->get(0).value(QStringLiteral("key")).toString(), QStringLiteral("a"));
            QCOMPARE(list->get(0).value(QStringLiteral("name")).toString(), QStringLiteral("Alpha"));
            QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("b"));
            QCOMPARE(list->get(1).value(QStringLiteral("name")).toString(), QStringLiteral("Beta"));
            QCOMPARE(wifi->spectrum()->barCount(), 3);
            QCOMPARE(wifi->spectrum()->bars().at(0).toDouble(), 0.25);
            QCOMPARE(wifi->series()->count(), 3);
            QCOMPARE(wifi->series()->latest(), 4.5);

            QSignalSpy changeSpy(list, &QAbstractItemModel::dataChanged);
            QSignalSpy resetSpy(list, &QAbstractItemModel::modelReset);
            QSignalSpy insertSpy(list, &QAbstractItemModel::rowsInserted);
            QSignalSpy removeSpy(list, &QAbstractItemModel::rowsRemoved);
            QSignalSpy moveSpy(list, &QAbstractItemModel::rowsMoved);

            const CallResult patch = callSync(
                core, QStringLiteral("debug.publish_patch"),
                QVariantMap{
                    {QStringLiteral("topic"), QStringLiteral("live.wifi")},
                    {QStringLiteral("rev"), QVariant::fromValue<quint64>(2)},
                    {QStringLiteral("fields"),
                     QVariantMap{{QStringLiteral("ssid"), QStringLiteral("live-net2")},
                                 {QStringLiteral("online"), true},
                                 {QStringLiteral("extra"), QStringLiteral("yes")}}}});
            QVERIFY2(patch.replied && patch.ok, qPrintable(patch.error));
            QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 2, 3000);
            QCOMPARE(wifi->data()->value(QStringLiteral("ssid")).toString(),
                     QStringLiteral("live-net2"));
            QCOMPARE(wifi->data()->value(QStringLiteral("extra")).toString(), QStringLiteral("yes"));
            QCOMPARE(resetSpy.count(), 0);
            QCOMPARE(list->rowCount(), 2);

            auto publishDelta = [&core](quint64 rev, const QVariantList &ops) {
                return callSync(core, QStringLiteral("debug.publish_list_delta"),
                                QVariantMap{{QStringLiteral("topic"), QStringLiteral("live.wifi")},
                                            {QStringLiteral("rev"), QVariant::fromValue<quint64>(rev)},
                                            {QStringLiteral("ops"), ops}});
            };

            const QVariantMap rowC{{QStringLiteral("key"), QStringLiteral("c")},
                                   {QStringLiteral("name"), QStringLiteral("Charlie")},
                                   {QStringLiteral("v"), 3}};
            const QVariantMap rowB2{{QStringLiteral("key"), QStringLiteral("b")},
                                    {QStringLiteral("name"), QStringLiteral("Beta2")},
                                    {QStringLiteral("v"), 20}};
            const CallResult upsertDelta = publishDelta(
                3, QVariantList{
                       QVariantMap{{QStringLiteral("op"), QStringLiteral("upsert")},
                                   {QStringLiteral("key"), QStringLiteral("c")},
                                   {QStringLiteral("row"), rowC}},
                       QVariantMap{{QStringLiteral("op"), QStringLiteral("upsert")},
                                   {QStringLiteral("key"), QStringLiteral("b")},
                                   {QStringLiteral("row"), rowB2}},
                   });
            QVERIFY2(upsertDelta.replied && upsertDelta.ok, qPrintable(upsertDelta.error));
            QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 3, 3000);
            QCOMPARE(list->rowCount(), 3);
            QCOMPARE(list->get(0).value(QStringLiteral("key")).toString(), QStringLiteral("a"));
            QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("b"));
            QCOMPARE(list->get(1).value(QStringLiteral("name")).toString(), QStringLiteral("Beta2"));
            QCOMPARE(list->get(1).value(QStringLiteral("v")).toInt(), 20);
            QCOMPARE(list->get(2).value(QStringLiteral("key")).toString(), QStringLiteral("c"));
            QCOMPARE(list->get(2).value(QStringLiteral("name")).toString(), QStringLiteral("Charlie"));
            QCOMPARE(insertSpy.count(), 1);
            QCOMPARE(changeSpy.count(), 1);
            QCOMPARE(resetSpy.count(), 0);

            const CallResult moveForward = publishDelta(
                4, QVariantList{QVariantMap{{QStringLiteral("op"), QStringLiteral("move")},
                                            {QStringLiteral("key"), QStringLiteral("a")},
                                            {QStringLiteral("index"), QVariant::fromValue<quint64>(2)}}});
            QVERIFY2(moveForward.replied && moveForward.ok, qPrintable(moveForward.error));
            QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 4, 3000);
            QCOMPARE(list->get(0).value(QStringLiteral("key")).toString(), QStringLiteral("b"));
            QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("c"));
            QCOMPARE(list->get(2).value(QStringLiteral("key")).toString(), QStringLiteral("a"));
            QCOMPARE(moveSpy.count(), 1);
            QCOMPARE(changeSpy.count(), 1);
            QCOMPARE(resetSpy.count(), 0);

            const CallResult moveBackward = publishDelta(
                5, QVariantList{QVariantMap{{QStringLiteral("op"), QStringLiteral("move")},
                                            {QStringLiteral("key"), QStringLiteral("a")},
                                            {QStringLiteral("index"), QVariant::fromValue<quint64>(0)}}});
            QVERIFY2(moveBackward.replied && moveBackward.ok, qPrintable(moveBackward.error));
            QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 5, 3000);
            QCOMPARE(list->get(0).value(QStringLiteral("key")).toString(), QStringLiteral("a"));
            QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("b"));
            QCOMPARE(list->get(2).value(QStringLiteral("key")).toString(), QStringLiteral("c"));
            QCOMPARE(moveSpy.count(), 2);
            QCOMPARE(changeSpy.count(), 1);
            QCOMPARE(resetSpy.count(), 0);

            changeSpy.clear();
            const CallResult patchDelta = publishDelta(
                6, QVariantList{QVariantMap{{QStringLiteral("op"), QStringLiteral("patch")},
                                            {QStringLiteral("key"), QStringLiteral("b")},
                                            {QStringLiteral("fields"),
                                             QVariantMap{{QStringLiteral("name"),
                                                          QStringLiteral("Beta3")}}}}});
            QVERIFY2(patchDelta.replied && patchDelta.ok, qPrintable(patchDelta.error));
            QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 6, 3000);
            QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("b"));
            QCOMPARE(list->get(1).value(QStringLiteral("name")).toString(), QStringLiteral("Beta3"));
            QCOMPARE(list->get(1).value(QStringLiteral("v")).toInt(), 20);
            QCOMPARE(changeSpy.count(), 1);
            QCOMPARE(resetSpy.count(), 0);
            QCOMPARE(insertSpy.count(), 1);
            QCOMPARE(removeSpy.count(), 0);
            QCOMPARE(moveSpy.count(), 2);
            const QHash<int, QByteArray> roles = list->roleNames();
            const QList<int> changedRoles = qvariant_cast<QList<int>>(changeSpy.last().at(2));
            QVERIFY(changedRoles.contains(NosdListModel::RowDataRole));
            QVERIFY(changedRoles.contains(roles.key(QByteArrayLiteral("name"))));
            QVERIFY(!changedRoles.contains(roles.key(QByteArrayLiteral("v"))));
            QVERIFY(!changedRoles.contains(roles.key(QByteArrayLiteral("key"))));

            const CallResult removeDelta = publishDelta(
                7, QVariantList{QVariantMap{{QStringLiteral("op"), QStringLiteral("remove")},
                                            {QStringLiteral("key"), QStringLiteral("a")}}});
            QVERIFY2(removeDelta.replied && removeDelta.ok, qPrintable(removeDelta.error));
            QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 7, 3000);
            QCOMPARE(list->rowCount(), 2);
            QCOMPARE(list->get(0).value(QStringLiteral("key")).toString(), QStringLiteral("b"));
            QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("c"));
            QCOMPARE(removeSpy.count(), 1);
            QCOMPARE(changeSpy.count(), 1);
            QCOMPARE(resetSpy.count(), 0);

            QSignalSpy coreEventSpy(&core, &NosdCore::eventReceived);
            QSignalSpy topicEventSpy(wifi, &NosdTopicState::eventReceived);
            const CallResult event = callSync(
                core, QStringLiteral("debug.publish_event"),
                QVariantMap{{QStringLiteral("topic"), QStringLiteral("live.wifi")},
                            {QStringLiteral("name"), QStringLiteral("tick")},
                            {QStringLiteral("payload"),
                             QVariantMap{{QStringLiteral("seq"), 1},
                                         {QStringLiteral("msg"), QStringLiteral("hello")}}}});
            QVERIFY2(event.replied && event.ok, qPrintable(event.error));
            QTRY_VERIFY_WITH_TIMEOUT(coreEventSpy.count() == 1 && topicEventSpy.count() == 1,
                                     3000);
            QCOMPARE(coreEventSpy.at(0).at(0).toString(), QStringLiteral("live.wifi"));
            QCOMPARE(coreEventSpy.at(0).at(1).toString(), QStringLiteral("tick"));
            QCOMPARE(coreEventSpy.at(0).at(2).toMap().value(QStringLiteral("msg")).toString(),
                     QStringLiteral("hello"));
            QCOMPARE(topicEventSpy.at(0).at(0).toString(), QStringLiteral("tick"));
            QCOMPARE(topicEventSpy.at(0).at(1).toMap().value(QStringLiteral("seq")).toLongLong(),
                     qint64(1));

            sub.setActive(false);
            QVERIFY2(waitActive(QStringList(), 3000),
                     "daemon active topics not cleared after unsubscribe");
            QVERIFY(core.activeTopics().isEmpty());

            // 再次订阅：daemon 重放缓存状态，与 Rust 端最终状态对照
            sub.setActive(true);
            QVERIFY2(waitActive(QStringList{QStringLiteral("live.wifi")}, 3000),
                     "resubscribe did not activate live.wifi");
            QTRY_VERIFY_WITH_TIMEOUT(resetSpy.count() == 1, 3000);
            QCOMPARE(list->rowCount(), 2);
            QCOMPARE(list->get(0).value(QStringLiteral("key")).toString(), QStringLiteral("b"));
            QCOMPARE(list->get(0).value(QStringLiteral("name")).toString(), QStringLiteral("Beta3"));
            QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("c"));
            QCOMPARE(wifi->data()->value(QStringLiteral("ssid")).toString(),
                     QStringLiteral("live-net2"));
            QCOMPARE(wifi->data()->value(QStringLiteral("extra")).toString(), QStringLiteral("yes"));

            sub.setActive(false);
            QVERIFY2(waitActive(QStringList(), 3000),
                     "daemon active topics not cleared after final unsubscribe");
        }
        QVERIFY(core.activeTopics().isEmpty());

        daemon.stop();
        QVERIFY(!daemon.isRunning());
        QVERIFY(!QFile::exists(socketPath));
    }
    QVERIFY(!QFile::exists(socketPath));
}

QTEST_MAIN(TestLiveDaemon)
#include "test_live_daemon.moc"
