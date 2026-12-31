#include "cbor_codec.hpp"
#include "domain_object.hpp"
#include "list_model.hpp"
#include "nosd_core.hpp"
#include "ring_series.hpp"
#include "subscription.hpp"
#include "transport.hpp"

#include <QAbstractItemModel>
#include <QCoreApplication>
#include <QDir>
#include <QJSEngine>
#include <QLocalServer>
#include <QLocalSocket>
#include <QMetaType>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQmlPropertyMap>
#include <QScopedPointer>
#include <QSet>
#include <QSignalSpy>
#include <QTest>
#include <QTimer>

#include <cstring>
#include <functional>

namespace {

int g_socketCounter = 0;

QString uniqueSocketPath()
{
    return QDir::tempPath()
        + QStringLiteral("/nosd-bridge-test-%1-%2.sock")
              .arg(QCoreApplication::applicationPid())
              .arg(++g_socketCounter);
}

class MockDaemon : public QObject
{
public:
    explicit MockDaemon(QObject *parent = nullptr)
        : QObject(parent)
    {
        connect(&m_server, &QLocalServer::newConnection, this, [this] { onNewConnection(); });
    }

    ~MockDaemon() override { stop(); }

    bool listen(const QString &path)
    {
        stop();
        QLocalServer::removeServer(path);
        m_path = path;
        return m_server.listen(path);
    }

    void stop()
    {
        if (m_client) {
            m_client->disconnect(this);
            m_client->abort();
            m_client = nullptr;
        }
        m_server.close();
        if (!m_path.isEmpty())
            QLocalServer::removeServer(m_path);
        m_path.clear();
        m_buffer.clear();
    }

    bool send(const QVariantMap &msg) { return sendRaw(encodeFrame(msg)); }

    bool sendRaw(const QByteArray &bytes)
    {
        if (!m_client || m_client->state() != QLocalSocket::ConnectedState)
            return false;
        const qint64 written = m_client->write(bytes);
        m_client->flush();
        return written == bytes.size();
    }

    void dropClient()
    {
        if (m_client)
            m_client->abort();
    }

    QLocalSocket *client() const { return m_client; }
    int connectionCount() const { return m_connectionCount; }

    QList<QVariantMap> messages;
    QList<QByteArray> payloads;
    bool autoWelcome = true;
    QString welcomeVersion = QStringLiteral("test-daemon-1.0");
    QVariantList welcomeCaps{QStringLiteral("audio"), QStringLiteral("system")};
    std::function<void(const QVariantMap &)> onMessage;

private:
    void onNewConnection()
    {
        while (QLocalSocket *sock = m_server.nextPendingConnection()) {
            if (m_client) {
                sock->abort();
                sock->deleteLater();
                continue;
            }
            m_client = sock;
            ++m_connectionCount;
            m_buffer.clear();
            connect(sock, &QLocalSocket::readyRead, this, [this] { onReadyRead(); });
            connect(sock, &QLocalSocket::disconnected, this, [this, sock] {
                if (m_client == sock)
                    m_client = nullptr;
                sock->deleteLater();
            });
        }
    }

    void onReadyRead()
    {
        if (!m_client)
            return;
        m_buffer.append(m_client->readAll());
        while (m_buffer.size() >= 4) {
            const auto *h = reinterpret_cast<const uchar *>(m_buffer.constData());
            const quint32 len = quint32(h[0]) | (quint32(h[1]) << 8) | (quint32(h[2]) << 16)
                | (quint32(h[3]) << 24);
            if (len == 0 || len > kNosdMaxFrameLen) {
                m_buffer.clear();
                return;
            }
            if (m_buffer.size() < 4 + qsizetype(len))
                return;
            const QByteArray payload = m_buffer.mid(4, qsizetype(len));
            m_buffer.remove(0, 4 + qsizetype(len));
            QVariant decoded;
            QString error;
            if (!decodeFramePayload(payload, decoded, &error))
                continue;
            const QVariantMap msg = decoded.toMap();
            messages.append(msg);
            payloads.append(payload);
            if (onMessage)
                onMessage(msg);
            if (!m_client)
                return;
            if (autoWelcome && msg.value(QStringLiteral("type")).toString() == QLatin1String("hello")) {
                QVariantMap welcome;
                welcome.insert(QStringLiteral("type"), QStringLiteral("welcome"));
                welcome.insert(QStringLiteral("proto"), QVariant::fromValue<quint64>(1));
                welcome.insert(QStringLiteral("version"), welcomeVersion);
                welcome.insert(QStringLiteral("capabilities"), welcomeCaps);
                send(welcome);
            }
        }
    }

    QLocalServer m_server;
    QLocalSocket *m_client = nullptr;
    QByteArray m_buffer;
    QString m_path;
    int m_connectionCount = 0;
};

QVariantMap findCallMessage(const MockDaemon &mock, quint64 id)
{
    for (const QVariantMap &msg : mock.messages) {
        if (msg.value(QStringLiteral("type")).toString() == QLatin1String("call")
            && msg.value(QStringLiteral("id")).toULongLong() == id)
            return msg;
    }
    return {};
}

int findTopicsIndex(const MockDaemon &mock, int from, const QString &type,
                    const QString &topic)
{
    for (int i = qMax(0, from); i < mock.messages.size(); ++i) {
        const QVariantMap &msg = mock.messages.at(i);
        if (msg.value(QStringLiteral("type")).toString() == type
            && msg.value(QStringLiteral("topics")).toStringList().contains(topic))
            return i;
    }
    return -1;
}

bool hasTopicsMessage(const MockDaemon &mock, int from, const QString &type,
                      const QStringList &expected)
{
    for (int i = qMax(0, from); i < mock.messages.size(); ++i) {
        const QVariantMap &msg = mock.messages.at(i);
        if (msg.value(QStringLiteral("type")).toString() == type
            && msg.value(QStringLiteral("topics")).toStringList() == expected)
            return true;
    }
    return false;
}

} // namespace

class TestTransportAndCore : public QObject
{
    Q_OBJECT
private slots:
    void socketPathResolution();
    void transportHandshakeAndFraming();
    void transportRejectsInvalidFrames();
    void transportAutoReconnectAndManualDisconnect();
    void transportReconnectsAfterMissingSocket();
    void ringSeriesAndSpectrum();
    void coreProtocolFlow();
    void topicSignalsSeeCurrentFrame();
    void coreSubscriptionsCallsAndCleanup();
    void subscriptionAndQmlPlugin();
};

void TestTransportAndCore::transportHandshakeAndFraming()
{
    const QString path = uniqueSocketPath();
    MockDaemon mock;
    QVERIFY(mock.listen(path));

    NosdTransport transport;
    transport.setAutoReconnect(false);
    transport.setSocketPath(path);
    QCOMPARE(transport.connecting(), false);
    QVERIFY(!transport.connected());

    QSignalSpy welcomedSpy(&transport, &NosdTransport::welcomed);
    QSignalSpy connectedSpy(&transport, &NosdTransport::connectedChanged);
    QSignalSpy connectingSpy(&transport, &NosdTransport::connectingChanged);
    QSignalSpy errorSpy(&transport, &NosdTransport::errorOccurred);
    QSignalSpy disconnectedSpy(&transport, &NosdTransport::disconnected);
    QSignalSpy messageSpy(&transport, &NosdTransport::messageReceived);

    transport.connectToDaemon();
    QTRY_VERIFY_WITH_TIMEOUT(transport.connected(), 2000);
    QCOMPARE(transport.connecting(), false);
    QCOMPARE(errorSpy.count(), 0);
    QVERIFY(connectedSpy.count() >= 1);
    QCOMPARE(connectedSpy.last().at(0).toBool(), true);
    QVERIFY(connectingSpy.count() >= 2);
    QCOMPARE(welcomedSpy.count(), 1);
    QCOMPARE(welcomedSpy.at(0).at(0).toString(), mock.welcomeVersion);
    QCOMPARE(welcomedSpy.at(0).at(1).toList(), mock.welcomeCaps);
    QCOMPARE(transport.socketPath(), path);

    QTRY_VERIFY_WITH_TIMEOUT(!mock.messages.isEmpty(), 1000);
    {
        const QVariantMap hello = mock.messages.first();
        QCOMPARE(hello.value(QStringLiteral("type")).toString(), QStringLiteral("hello"));
        QCOMPARE(hello.value(QStringLiteral("proto")).typeId(), int(QMetaType::LongLong));
        QCOMPARE(hello.value(QStringLiteral("proto")).toULongLong(), quint64(1));
        QCOMPARE(hello.value(QStringLiteral("client")).toString(), QStringLiteral("shell"));
        QCOMPARE(hello.value(QStringLiteral("pid")).toULongLong(),
                 quint64(QCoreApplication::applicationPid()));
        QVERIFY(hello.value(QStringLiteral("pid")).typeId() != QMetaType::Double);

        const QByteArray &payload = mock.payloads.first();
        const int protoPos = payload.indexOf(QByteArray("\x65proto", 6));
        QVERIFY(protoPos >= 0);
        QCOMPARE(uchar(payload.at(protoPos + 6)), uchar(0x01));
        const int pidPos = payload.indexOf(QByteArray("\x63pid", 4));
        QVERIFY(pidPos >= 0);
        QCOMPARE(uchar(payload.at(pidPos + 4)) >> 5, uchar(0));
    }

    // 粘包：一次写两帧
    const QVariantMap snap{{QStringLiteral("type"), QStringLiteral("snapshot")},
                           {QStringLiteral("topic"), QStringLiteral("t")},
                           {QStringLiteral("rev"), QVariant::fromValue<quint64>(1)},
                           {QStringLiteral("state"), QVariantMap{{QStringLiteral("x"), 1}}}};
    const QVariantMap event{{QStringLiteral("type"), QStringLiteral("event")},
                            {QStringLiteral("topic"), QStringLiteral("t")},
                            {QStringLiteral("name"), QStringLiteral("ev")},
                            {QStringLiteral("payload"), QVariantMap{{QStringLiteral("p"), 2}}}};
    QVERIFY(mock.sendRaw(encodeFrame(snap) + encodeFrame(event)));
    QTRY_VERIFY_WITH_TIMEOUT(messageSpy.count() >= 2, 2000);
    QCOMPARE(messageSpy.at(0).at(0).toMap().value(QStringLiteral("type")).toString(),
             QStringLiteral("snapshot"));
    QCOMPARE(messageSpy.at(1).at(0).toMap().value(QStringLiteral("type")).toString(),
             QStringLiteral("event"));

    // 半包：帧头与 payload 分片到达
    const QVariantMap patch{{QStringLiteral("type"), QStringLiteral("patch")},
                            {QStringLiteral("topic"), QStringLiteral("t")},
                            {QStringLiteral("rev"), QVariant::fromValue<quint64>(2)},
                            {QStringLiteral("fields"), QVariantMap{{QStringLiteral("x"), 2}}}};
    const QByteArray patchFrame = encodeFrame(patch);
    messageSpy.clear();
    QVERIFY(mock.sendRaw(patchFrame.left(1)));
    QTest::qWait(20);
    QVERIFY(mock.sendRaw(patchFrame.mid(1, 2)));
    QTest::qWait(20);
    QVERIFY(mock.sendRaw(patchFrame.mid(3)));
    QTRY_VERIFY_WITH_TIMEOUT(messageSpy.count() == 1, 2000);
    QCOMPARE(messageSpy.at(0).at(0).toMap().value(QStringLiteral("type")).toString(),
             QStringLiteral("patch"));
    QCOMPARE(messageSpy.at(0).at(0).toMap().value(QStringLiteral("rev")).toULongLong(), quint64(2));

    // 手动断开后不再连接
    disconnectedSpy.clear();
    transport.disconnectFromDaemon();
    QCOMPARE(transport.connected(), false);
    QCOMPARE(transport.connecting(), false);
    QVERIFY(disconnectedSpy.count() >= 1);
    QVERIFY(!transport.send(QVariantMap{{QStringLiteral("type"), QStringLiteral("sub")},
                                       {QStringLiteral("topics"), QStringList{QStringLiteral("x")}}}));
    QTest::qWait(150);
    QCOMPARE(transport.connected(), false);
    QCOMPARE(mock.connectionCount(), 1);
}

void TestTransportAndCore::transportRejectsInvalidFrames()
{
    // len == 0
    {
        const QString path = uniqueSocketPath();
        MockDaemon mock;
        mock.autoWelcome = false;
        QVERIFY(mock.listen(path));
        NosdTransport transport;
        transport.setAutoReconnect(false);
        transport.setSocketPath(path);
        QSignalSpy errorSpy(&transport, &NosdTransport::errorOccurred);
        QSignalSpy disconnectedSpy(&transport, &NosdTransport::disconnected);
        transport.connectToDaemon();
        QTRY_VERIFY_WITH_TIMEOUT(mock.client() != nullptr && mock.messages.size() == 1, 2000);
        QVERIFY(transport.connecting());
        QVERIFY(!transport.connected());
        QVERIFY(mock.sendRaw(QByteArray(4, '\0')));
        QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 1, 2000);
        QVERIFY(errorSpy.last().at(0).toString().contains(QStringLiteral("invalid frame length")));
        QCOMPARE(transport.connected(), false);
        QCOMPARE(transport.connecting(), false);
        QVERIFY(disconnectedSpy.count() >= 1);
        QCOMPARE(mock.messages.size(), 1);
    }

    // len > 16 MiB
    {
        const QString path = uniqueSocketPath();
        MockDaemon mock;
        mock.autoWelcome = false;
        QVERIFY(mock.listen(path));
        NosdTransport transport;
        transport.setAutoReconnect(false);
        transport.setSocketPath(path);
        QSignalSpy errorSpy(&transport, &NosdTransport::errorOccurred);
        transport.connectToDaemon();
        QTRY_VERIFY_WITH_TIMEOUT(mock.client() != nullptr && mock.messages.size() == 1, 2000);
        const quint32 big = kNosdMaxFrameLen + 1;
        QByteArray header(4, '\0');
        for (int i = 0; i < 4; ++i)
            header[i] = char((big >> (8 * i)) & 0xff);
        QVERIFY(mock.sendRaw(header));
        QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 1, 2000);
        QVERIFY(errorSpy.last().at(0).toString().contains(QStringLiteral("invalid frame length")));
        QCOMPARE(transport.connected(), false);
        QCOMPARE(transport.connecting(), false);
    }

    // 非法 CBOR payload
    {
        const QString path = uniqueSocketPath();
        MockDaemon mock;
        mock.autoWelcome = false;
        QVERIFY(mock.listen(path));
        NosdTransport transport;
        transport.setAutoReconnect(false);
        transport.setSocketPath(path);
        QSignalSpy errorSpy(&transport, &NosdTransport::errorOccurred);
        QSignalSpy disconnectedSpy(&transport, &NosdTransport::disconnected);
        transport.connectToDaemon();
        QTRY_VERIFY_WITH_TIMEOUT(mock.client() != nullptr && mock.messages.size() == 1, 2000);
        QByteArray frame;
        frame.append(char(1));
        frame.append(char(0));
        frame.append(char(0));
        frame.append(char(0));
        frame.append(char(0xff));
        QVERIFY(mock.sendRaw(frame));
        QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 1, 2000);
        QVERIFY(errorSpy.last().at(0).toString().contains(QStringLiteral("invalid frame payload")));
        QCOMPARE(transport.connected(), false);
        QCOMPARE(transport.connecting(), false);
        QVERIFY(disconnectedSpy.count() >= 1);
    }

    // 非 Map payload
    {
        const QString path = uniqueSocketPath();
        MockDaemon mock;
        mock.autoWelcome = false;
        QVERIFY(mock.listen(path));
        NosdTransport transport;
        transport.setAutoReconnect(false);
        transport.setSocketPath(path);
        QSignalSpy errorSpy(&transport, &NosdTransport::errorOccurred);
        transport.connectToDaemon();
        QTRY_VERIFY_WITH_TIMEOUT(mock.client() != nullptr && mock.messages.size() == 1, 2000);
        QString encodeError;
        const QByteArray payload = encodeCborValue(QVariantList{1, 2}, &encodeError);
        QVERIFY2(encodeError.isEmpty(), qPrintable(encodeError));
        QByteArray frame;
        const quint32 len = quint32(payload.size());
        for (int i = 0; i < 4; ++i)
            frame.append(char((len >> (8 * i)) & 0xff));
        frame.append(payload);
        QVERIFY(mock.sendRaw(frame));
        QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 1, 2000);
        QVERIFY(errorSpy.last().at(0).toString().contains(QStringLiteral("not a CBOR map")));
        QCOMPARE(transport.connected(), false);
        QCOMPARE(transport.connecting(), false);
    }

    // 协议错误触发自动重连
    {
        const QString path = uniqueSocketPath();
        MockDaemon mock;
        mock.autoWelcome = false;
        QVERIFY(mock.listen(path));
        NosdTransport transport;
        transport.setSocketPath(path);
        QSignalSpy errorSpy(&transport, &NosdTransport::errorOccurred);
        QTRY_VERIFY_WITH_TIMEOUT(mock.connectionCount() == 1 && mock.messages.size() == 1, 2000);
        QVERIFY(mock.sendRaw(QByteArray(4, '\0')));
        QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 1, 2000);
        QTRY_VERIFY_WITH_TIMEOUT(mock.connectionCount() >= 2, 3000);
        QTRY_VERIFY_WITH_TIMEOUT(mock.messages.size() >= 2, 2000);
        QCOMPARE(mock.messages.at(1).value(QStringLiteral("type")).toString(),
                 QStringLiteral("hello"));
    }
}

void TestTransportAndCore::transportAutoReconnectAndManualDisconnect()
{
    const QString path = uniqueSocketPath();
    MockDaemon mock;
    QVERIFY(mock.listen(path));

    NosdTransport transport;
    transport.setSocketPath(path);
    QTRY_VERIFY_WITH_TIMEOUT(transport.connected(), 2000);
    QCOMPARE(mock.connectionCount(), 1);

    mock.dropClient();
    QTRY_VERIFY_WITH_TIMEOUT(!transport.connected(), 1500);
    QTRY_VERIFY_WITH_TIMEOUT(mock.connectionCount() == 2, 3000);
    QTRY_VERIFY_WITH_TIMEOUT(transport.connected(), 2000);

    transport.disconnectFromDaemon();
    QCOMPARE(transport.connected(), false);
    QCOMPARE(transport.connecting(), false);
    QTest::qWait(250);
    QCOMPARE(mock.connectionCount(), 2);
    QCOMPARE(transport.connected(), false);

    transport.connectToDaemon();
    QTRY_VERIFY_WITH_TIMEOUT(transport.connected(), 2000);
    QCOMPARE(mock.connectionCount(), 3);

    transport.setAutoReconnect(false);
    mock.dropClient();
    QTRY_VERIFY_WITH_TIMEOUT(!transport.connected(), 1500);
    QTest::qWait(250);
    QCOMPARE(mock.connectionCount(), 3);
}

void TestTransportAndCore::transportReconnectsAfterMissingSocket()
{
    const QString path = uniqueSocketPath();
    MockDaemon mock;
    NosdCore core;
    QSignalSpy errorSpy(&core, &NosdCore::lastErrorChanged);
    QSignalSpy connectedSpy(&core, &NosdCore::connectedChanged);
    core.setSocketPath(path);
    core.acquireTopics({QStringLiteral("late.topic")});

    // 首次连接不存在的 socket：Qt 6.12 会在 ConnectingState 同步发
    // errorOccurred(ServerNotFoundError)，必须回落出 connecting 并安排重连。
    QTRY_VERIFY_WITH_TIMEOUT(!core.lastError().isEmpty(), 2000);
    QTRY_VERIFY_WITH_TIMEOUT(!core.connecting(), 500);
    QVERIFY(!core.connected());
    QVERIFY(errorSpy.count() >= 1);

    QTest::qWait(150);
    QVERIFY(mock.listen(path));
    QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 3000);
    QTRY_VERIFY_WITH_TIMEOUT(core.daemonVersion() == mock.welcomeVersion, 2000);
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, 0, QStringLiteral("sub"), QStringList{QStringLiteral("late.topic")}),
        2000);
    QVERIFY(connectedSpy.count() >= 1);
}

void TestTransportAndCore::coreProtocolFlow()
{
    const QString path = uniqueSocketPath();
    MockDaemon mock;
    QVERIFY(mock.listen(path));

    NosdCore core;
    QSignalSpy connectedSpy(&core, &NosdCore::connectedChanged);
    QSignalSpy socketPathSpy(&core, &NosdCore::socketPathChanged);
    QSignalSpy versionSpy(&core, &NosdCore::daemonVersionChanged);
    QSignalSpy capsSpy(&core, &NosdCore::capabilitiesChanged);
    QSignalSpy eventSpy(&core, &NosdCore::eventReceived);

    core.setSocketPath(path);
    QCOMPARE(core.socketPath(), path);
    QVERIFY(socketPathSpy.count() >= 1);
    QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 2000);
    QCOMPARE(core.connecting(), false);
    QCOMPARE(core.daemonVersion(), mock.welcomeVersion);
    QCOMPARE(core.capabilities(), mock.welcomeCaps);
    QCOMPARE(core.lastError(), QString());
    QVERIFY(connectedSpy.count() >= 1);
    QVERIFY(versionSpy.count() >= 1);
    QVERIFY(capsSpy.count() >= 1);

    NosdTopicState *wifi = core.topic(QStringLiteral("net.wifi"));
    QVERIFY(wifi);
    QCOMPARE(core.topic(QStringLiteral("net.wifi")), wifi);
    QCOMPARE(wifi->topic(), QStringLiteral("net.wifi"));
    QCOMPARE(wifi->rev(), quint64(0));
    QCOMPARE(wifi->ready(), false);
    QVERIFY(wifi->data());
    QVERIFY(wifi->list());
    QVERIFY(wifi->series());
    QVERIFY(wifi->spectrum());
    QCOMPARE(core.stateMap(QStringLiteral("net.wifi")), wifi->data());
    QCOMPARE(core.listModel(QStringLiteral("net.wifi")), wifi->list());
    QCOMPARE(core.ringSeries(QStringLiteral("net.wifi")), wifi->series());

    QSignalSpy readySpy(wifi, &NosdTopicState::readyChanged);
    QSignalSpy revSpy(wifi, &NosdTopicState::revChanged);

    QByteArray barsBytes(12, '\0');
    auto putFloat = [&barsBytes](int index, float f) {
        quint32 bits = 0;
        std::memcpy(&bits, &f, sizeof bits);
        barsBytes[index * 4 + 0] = char(bits & 0xff);
        barsBytes[index * 4 + 1] = char((bits >> 8) & 0xff);
        barsBytes[index * 4 + 2] = char((bits >> 16) & 0xff);
        barsBytes[index * 4 + 3] = char((bits >> 24) & 0xff);
    };
    putFloat(0, 0.25f);
    putFloat(1, 0.5f);
    putFloat(2, 0.75f);

    const QVariantMap snapshotState{
        {QStringLiteral("ssid"), QStringLiteral("home")},
        {QStringLiteral("online"), true},
        {QStringLiteral("signal"), 77},
        {QStringLiteral("rows"),
         QVariantList{
             QVariantMap{{QStringLiteral("key"), QStringLiteral("a")},
                         {QStringLiteral("name"), QStringLiteral("Alpha")},
                         {QStringLiteral("v"), 1}},
             QVariantMap{{QStringLiteral("key"), QStringLiteral("b")},
                         {QStringLiteral("name"), QStringLiteral("Beta")},
                         {QStringLiteral("v"), 2}}}},
        {QStringLiteral("bars"), barsBytes},
        {QStringLiteral("samples"), QVariantList{1.5, -2.0, 4.5}},
    };
    QVERIFY(mock.send(QVariantMap{{QStringLiteral("type"), QStringLiteral("snapshot")},
                                  {QStringLiteral("topic"), QStringLiteral("net.wifi")},
                                  {QStringLiteral("rev"), QVariant::fromValue<quint64>(1)},
                                  {QStringLiteral("state"), snapshotState}}));
    QTRY_VERIFY_WITH_TIMEOUT(wifi->ready() && wifi->rev() == 1, 2000);
    QCOMPARE(readySpy.count(), 1);
    QCOMPARE(revSpy.count(), 1);
    QCOMPARE(wifi->data()->value(QStringLiteral("ssid")).toString(), QStringLiteral("home"));
    QCOMPARE(wifi->data()->value(QStringLiteral("online")).toBool(), true);
    QCOMPARE(wifi->data()->value(QStringLiteral("signal")).toInt(), 77);
    QVERIFY(!wifi->data()->contains(QStringLiteral("rows")));
    QVERIFY(!wifi->data()->contains(QStringLiteral("bars")));
    QVERIFY(!wifi->data()->contains(QStringLiteral("samples")));
    QCOMPARE(wifi->list()->rowCount(), 2);
    QCOMPARE(wifi->list()->get(0).value(QStringLiteral("name")).toString(),
             QStringLiteral("Alpha"));
    QCOMPARE(wifi->spectrum()->barCount(), 3);
    QVERIFY(wifi->spectrum()->active());
    QCOMPARE(wifi->spectrum()->bars().at(0).toDouble(), 0.25);
    QCOMPARE(wifi->spectrum()->bars().at(1).toDouble(), 0.5);
    QCOMPARE(wifi->spectrum()->bars().at(2).toDouble(), 0.75);
    QCOMPARE(wifi->series()->count(), 3);
    QCOMPARE(wifi->series()->values(), (QVariantList{1.5, -2.0, 4.5}));
    QCOMPARE(wifi->series()->latest(), 4.5);
    QCOMPARE(wifi->series()->min(), -2.0);
    QCOMPARE(wifi->series()->max(), 4.5);

    QVERIFY(mock.send(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("patch")},
        {QStringLiteral("topic"), QStringLiteral("net.wifi")},
        {QStringLiteral("rev"), QVariant::fromValue<quint64>(2)},
        {QStringLiteral("fields"),
         QVariantMap{{QStringLiteral("ssid"), QStringLiteral("home2")},
                     {QStringLiteral("online"), true},
                     {QStringLiteral("extra"), QStringLiteral("yes")}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 2, 2000);
    QCOMPARE(wifi->data()->value(QStringLiteral("ssid")).toString(), QStringLiteral("home2"));
    QCOMPARE(wifi->data()->value(QStringLiteral("online")).toBool(), true);
    QCOMPARE(wifi->data()->value(QStringLiteral("extra")).toString(), QStringLiteral("yes"));

    QVERIFY(mock.send(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("patch")},
        {QStringLiteral("topic"), QStringLiteral("net.wifi")},
        {QStringLiteral("rev"), QVariant::fromValue<quint64>(3)},
        {QStringLiteral("fields"), QVariantMap{{QStringLiteral("online"), true}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 3, 2000);
    QCOMPARE(wifi->data()->value(QStringLiteral("online")).toBool(), true);

    QVERIFY(mock.send(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("snapshot")},
        {QStringLiteral("topic"), QStringLiteral("net.wifi")},
        {QStringLiteral("rev"), QVariant::fromValue<quint64>(4)},
        {QStringLiteral("state"), QVariantMap{{QStringLiteral("ssid"), QStringLiteral("home3")}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(wifi->rev() == 4, 2000);
    QCOMPARE(wifi->data()->value(QStringLiteral("ssid")).toString(), QStringLiteral("home3"));
    QVERIFY(!wifi->data()->value(QStringLiteral("online")).isValid());
    QVERIFY(!wifi->data()->value(QStringLiteral("extra")).isValid());
    QVERIFY(!wifi->data()->value(QStringLiteral("signal")).isValid());
    QCOMPARE(wifi->list()->rowCount(), 0);
    QCOMPARE(wifi->spectrum()->barCount(), 0);
    QVERIFY(!wifi->spectrum()->active());
    QCOMPARE(wifi->series()->count(), 0);
    QVERIFY(wifi->ready());
    QCOMPARE(readySpy.count(), 1);

    NosdTopicState *listTopic = core.topic(QStringLiteral("list.topic"));
    const QVariantMap rowA{{QStringLiteral("key"), QStringLiteral("a")},
                           {QStringLiteral("val"), 1}};
    const QVariantMap rowB{{QStringLiteral("key"), QStringLiteral("b")},
                           {QStringLiteral("val"), 2}};
    const QVariantMap listState{{QStringLiteral("rows"), QVariantList{rowA, rowB}}};
    QVariantMap listSnapshot;
    listSnapshot.insert(QStringLiteral("type"), QStringLiteral("snapshot"));
    listSnapshot.insert(QStringLiteral("topic"), QStringLiteral("list.topic"));
    listSnapshot.insert(QStringLiteral("rev"), QVariant::fromValue<quint64>(1));
    listSnapshot.insert(QStringLiteral("state"), listState);
    QVERIFY(mock.send(listSnapshot));
    QTRY_VERIFY_WITH_TIMEOUT(listTopic->rev() == 1 && listTopic->list()->rowCount() == 2, 2000);
    NosdListModel *list = core.listModel(QStringLiteral("list.topic"));
    QCOMPARE(list, listTopic->list());
    QSignalSpy listChangeSpy(list, &QAbstractItemModel::dataChanged);
    QSignalSpy listResetSpy(list, &QAbstractItemModel::modelReset);
    QSignalSpy listMoveSpy(list, &QAbstractItemModel::rowsMoved);
    const QVariantMap rowC{{QStringLiteral("key"), QStringLiteral("c")},
                           {QStringLiteral("val"), 3}};
    QVariantMap opUpsert;
    opUpsert.insert(QStringLiteral("op"), QStringLiteral("upsert"));
    opUpsert.insert(QStringLiteral("key"), QStringLiteral("c"));
    opUpsert.insert(QStringLiteral("row"), rowC);
    QVariantMap opPatch;
    opPatch.insert(QStringLiteral("op"), QStringLiteral("patch"));
    opPatch.insert(QStringLiteral("key"), QStringLiteral("a"));
    opPatch.insert(QStringLiteral("fields"), QVariantMap{{QStringLiteral("val"), 10}});
    QVariantMap opRemove;
    opRemove.insert(QStringLiteral("op"), QStringLiteral("remove"));
    opRemove.insert(QStringLiteral("key"), QStringLiteral("b"));
    QVariantMap opMove;
    opMove.insert(QStringLiteral("op"), QStringLiteral("move"));
    opMove.insert(QStringLiteral("key"), QStringLiteral("c"));
    opMove.insert(QStringLiteral("index"), QVariant::fromValue<quint64>(0));
    const QVariantList deltaOps{opUpsert, opPatch, opRemove, opMove};
    QVariantMap listDelta;
    listDelta.insert(QStringLiteral("type"), QStringLiteral("list_delta"));
    listDelta.insert(QStringLiteral("topic"), QStringLiteral("list.topic"));
    listDelta.insert(QStringLiteral("rev"), QVariant::fromValue<quint64>(2));
    listDelta.insert(QStringLiteral("ops"), deltaOps);
    QVERIFY(mock.send(listDelta));
    QTRY_VERIFY_WITH_TIMEOUT(listTopic->rev() == 2, 2000);
    QCOMPARE(list->rowCount(), 2);
    QCOMPARE(list->get(0).value(QStringLiteral("key")).toString(), QStringLiteral("c"));
    QCOMPARE(list->get(1).value(QStringLiteral("key")).toString(), QStringLiteral("a"));
    QCOMPARE(list->get(1).value(QStringLiteral("val")).toInt(), 10);
    QCOMPARE(listChangeSpy.count(), 1);
    QCOMPARE(listResetSpy.count(), 0);
    QCOMPARE(listMoveSpy.count(), 1);

    NosdTopicState *eventTopic = core.topic(QStringLiteral("event.feed"));
    QSignalSpy topicEventSpy(eventTopic, &NosdTopicState::eventReceived);
    QVERIFY(mock.send(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("event")},
        {QStringLiteral("topic"), QStringLiteral("event.feed")},
        {QStringLiteral("name"), QStringLiteral("alert")},
        {QStringLiteral("payload"), QVariantMap{{QStringLiteral("msg"), QStringLiteral("hi")}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(eventSpy.count() == 1, 2000);
    QCOMPARE(eventSpy.at(0).at(0).toString(), QStringLiteral("event.feed"));
    QCOMPARE(eventSpy.at(0).at(1).toString(), QStringLiteral("alert"));
    QCOMPARE(eventSpy.at(0).at(2).toMap().value(QStringLiteral("msg")).toString(),
             QStringLiteral("hi"));
    QCOMPARE(topicEventSpy.count(), 1);
    QCOMPARE(topicEventSpy.at(0).at(0).toString(), QStringLiteral("alert"));
    QCOMPARE(topicEventSpy.at(0).at(1).toMap().value(QStringLiteral("msg")).toString(),
             QStringLiteral("hi"));
}

void TestTransportAndCore::topicSignalsSeeCurrentFrame()
{
    const QString path = uniqueSocketPath();
    MockDaemon mock;
    QVERIFY(mock.listen(path));

    const QString topicName = QStringLiteral("compositor.state");
    NosdCore core;
    core.setSocketPath(path);
    QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 2000);
    core.acquireTopics({topicName});
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, 0, QStringLiteral("sub"), QStringList{topicName}), 2000);

    NosdTopicState *state = core.topic(topicName);
    NosdListModel *list = state->list();

    // QML 在 onRevChanged/onReadyChanged 回调里同步读取本帧数据
    // （Modules/Bar/Widgets/Taskbar.qml:561），观察点必须记录回调当时看到的状态。
    struct Frame
    {
        quint64 rev = 0;
        bool ready = false;
        QString focused;
        QStringList rows;
        bool staleVisible = false;
    };
    auto capture = [state, list] {
        Frame frame;
        frame.rev = state->rev();
        frame.ready = state->ready();
        frame.focused = state->data()->value(QStringLiteral("focusedWindowId")).toString();
        frame.staleVisible = state->data()->value(QStringLiteral("stale")).isValid();
        for (int i = 0; i < list->rowCount(); ++i)
            frame.rows.append(list->get(i).value(QStringLiteral("key")).toString());
        return frame;
    };
    QList<Frame> revFrames;
    QList<Frame> readyFrames;
    QObject::connect(state, &NosdTopicState::revChanged, state,
                     [&] { revFrames.append(capture()); });
    QObject::connect(state, &NosdTopicState::readyChanged, state,
                     [&] { readyFrames.append(capture()); });
    QSignalSpy resetSpy(list, &QAbstractItemModel::modelReset);

    auto row = [](const QString &key) {
        return QVariantMap{{QStringLiteral("key"), key}, {QStringLiteral("val"), key}};
    };
    auto sendSnapshot = [&mock, &topicName](quint64 rev, const QVariantMap &snapshotState) {
        return mock.send(QVariantMap{{QStringLiteral("type"), QStringLiteral("snapshot")},
                                     {QStringLiteral("topic"), topicName},
                                     {QStringLiteral("rev"), QVariant::fromValue<quint64>(rev)},
                                     {QStringLiteral("state"), snapshotState}});
    };

    // 首快照：rev 与 ready 的回调都必须已经看到本帧的字段和列表。
    QVERIFY(sendSnapshot(1, QVariantMap{{QStringLiteral("focusedWindowId"), QStringLiteral("w1")},
                                        {QStringLiteral("stale"), QStringLiteral("gone")},
                                        {QStringLiteral("rows"),
                                         QVariantList{row(QStringLiteral("a")),
                                                      row(QStringLiteral("b"))}}}));
    QTRY_VERIFY_WITH_TIMEOUT(revFrames.size() == 1 && readyFrames.size() == 1, 2000);
    for (const Frame &frame : {revFrames.last(), readyFrames.last()}) {
        QCOMPARE(frame.rev, quint64(1));
        QCOMPARE(frame.focused, QStringLiteral("w1"));
        QCOMPARE(frame.rows, (QStringList{QStringLiteral("a"), QStringLiteral("b")}));
        QVERIFY(frame.staleVisible);
        QVERIFY(frame.ready);
    }
    QCOMPARE(resetSpy.count(), 1);

    const QVariantMap opUpsert{{QStringLiteral("op"), QStringLiteral("upsert")},
                              {QStringLiteral("key"), QStringLiteral("c")},
                              {QStringLiteral("row"), row(QStringLiteral("c"))}};
    const QVariantMap opRemove{{QStringLiteral("op"), QStringLiteral("remove")},
                               {QStringLiteral("key"), QStringLiteral("b")}};
    QVERIFY(mock.send(QVariantMap{{QStringLiteral("type"), QStringLiteral("list_delta")},
                                  {QStringLiteral("topic"), topicName},
                                  {QStringLiteral("rev"), QVariant::fromValue<quint64>(2)},
                                  {QStringLiteral("ops"), QVariantList{opUpsert, opRemove}}}));
    QTRY_VERIFY_WITH_TIMEOUT(revFrames.size() == 2, 2000);
    QCOMPARE(revFrames.last().rev, quint64(2));
    QCOMPARE(revFrames.last().rows, (QStringList{QStringLiteral("a"), QStringLiteral("c")}));
    QCOMPARE(resetSpy.count(), 1);

    QVERIFY(mock.send(QVariantMap{{QStringLiteral("type"), QStringLiteral("patch")},
                                  {QStringLiteral("topic"), topicName},
                                  {QStringLiteral("rev"), QVariant::fromValue<quint64>(3)},
                                  {QStringLiteral("fields"),
                                   QVariantMap{{QStringLiteral("focusedWindowId"),
                                                QStringLiteral("w2")}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(revFrames.size() == 3, 2000);
    QCOMPARE(revFrames.last().rev, quint64(3));
    QCOMPARE(revFrames.last().focused, QStringLiteral("w2"));
    QCOMPARE(revFrames.last().rows, (QStringList{QStringLiteral("a"), QStringLiteral("c")}));

    // 重连后新 daemon 的首快照 rev 与断线前相同，观察者仍必须收到一次通知。
    const int subFrom = int(mock.messages.size());
    mock.dropClient();
    QTRY_VERIFY_WITH_TIMEOUT(!core.connected(), 1500);
    QTRY_VERIFY_WITH_TIMEOUT(mock.connectionCount() == 2, 3000);
    QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 2000);
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, subFrom, QStringLiteral("sub"), QStringList{topicName}), 3000);

    QVERIFY(sendSnapshot(3, QVariantMap{{QStringLiteral("focusedWindowId"),
                                         QStringLiteral("w9")}}));
    QTRY_VERIFY_WITH_TIMEOUT(revFrames.size() == 4, 2000);
    QCOMPARE(revFrames.last().rev, quint64(3));
    QCOMPARE(revFrames.last().focused, QStringLiteral("w9"));
    QVERIFY(revFrames.last().rows.isEmpty());
    QVERIFY(!revFrames.last().staleVisible);
    QCOMPARE(readyFrames.size(), 1);
}

void TestTransportAndCore::coreSubscriptionsCallsAndCleanup()
{
    const QString path = uniqueSocketPath();
    MockDaemon mock;
    QVERIFY(mock.listen(path));

    QJSEngine jsEngine;
    NosdCore core(&jsEngine);
    QSignalSpy activeSpy(&core, &NosdCore::activeTopicsChanged);
    core.setSocketPath(path);
    QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 2000);

    core.acquireTopics(QStringList{QStringLiteral("t1"), QStringLiteral("t2")});
    QTRY_VERIFY_WITH_TIMEOUT(
        findTopicsIndex(mock, 0, QStringLiteral("sub"), QStringLiteral("t1")) >= 0, 2000);
    {
        const QVariantMap &msg =
            mock.messages.at(findTopicsIndex(mock, 0, QStringLiteral("sub"), QStringLiteral("t1")));
        QCOMPARE(msg.value(QStringLiteral("topics")).toStringList(),
                 (QStringList{QStringLiteral("t1"), QStringLiteral("t2")}));
    }
    QCOMPARE(core.activeTopics(), (QStringList{QStringLiteral("t1"), QStringLiteral("t2")}));
    QVERIFY(activeSpy.count() >= 1);

    int messageCount = mock.messages.size();
    core.acquireTopics(QStringList{QStringLiteral("t1")});
    QCOMPARE(core.activeTopics(), (QStringList{QStringLiteral("t1"), QStringLiteral("t2")}));
    QTest::qWait(40);
    QCOMPARE(mock.messages.size(), messageCount);

    core.releaseTopics(QStringList{QStringLiteral("t1")});
    QTest::qWait(40);
    QCOMPARE(mock.messages.size(), messageCount);
    QCOMPARE(core.activeTopics(), (QStringList{QStringLiteral("t1"), QStringLiteral("t2")}));

    core.releaseTopics(QStringList{QStringLiteral("t2")});
    QTRY_VERIFY_WITH_TIMEOUT(
        findTopicsIndex(mock, 0, QStringLiteral("unsub"), QStringLiteral("t2")) >= 0, 2000);
    QCOMPARE(core.activeTopics(), QStringList{QStringLiteral("t1")});

    core.releaseTopics(QStringList{QStringLiteral("t1")});
    QTRY_VERIFY_WITH_TIMEOUT(
        findTopicsIndex(mock, 0, QStringLiteral("unsub"), QStringLiteral("t1")) >= 0, 2000);
    QVERIFY(core.activeTopics().isEmpty());

    messageCount = mock.messages.size();
    core.releaseTopics(QStringList{QStringLiteral("never")});
    QTest::qWait(40);
    QCOMPARE(mock.messages.size(), messageCount);

    core.acquireTopics(QStringList{QStringLiteral("sub.a"), QStringLiteral("sub.b")});
    QTRY_VERIFY_WITH_TIMEOUT(
        findTopicsIndex(mock, 0, QStringLiteral("sub"), QStringLiteral("sub.a")) >= 0, 2000);

    mock.onMessage = [&mock](const QVariantMap &msg) {
        if (msg.value(QStringLiteral("type")).toString() != QLatin1String("call"))
            return;
        const QString method = msg.value(QStringLiteral("method")).toString();
        const quint64 id = msg.value(QStringLiteral("id")).toULongLong();
        if (method == QLatin1String("test.echo")) {
            const QVariantMap args = msg.value(QStringLiteral("args")).toMap();
            mock.send(QVariantMap{
                {QStringLiteral("type"), QStringLiteral("reply")},
                {QStringLiteral("id"), QVariant::fromValue<quint64>(id)},
                {QStringLiteral("ok"), true},
                {QStringLiteral("result"),
                 QVariantMap{{QStringLiteral("echo"), args.value(QStringLiteral("value"))},
                             {QStringLiteral("n"), args.value(QStringLiteral("n"))},
                             {QStringLiteral("f"), args.value(QStringLiteral("f"))}}}});
        } else if (method == QLatin1String("test.fail")) {
            mock.send(QVariantMap{{QStringLiteral("type"), QStringLiteral("reply")},
                                  {QStringLiteral("id"), QVariant::fromValue<quint64>(id)},
                                  {QStringLiteral("ok"), false},
                                  {QStringLiteral("error"), QStringLiteral("boom")}});
        } else if (method == QLatin1String("qml.ping")) {
            const QVariantMap args = msg.value(QStringLiteral("args")).toMap();
            mock.send(QVariantMap{
                {QStringLiteral("type"), QStringLiteral("reply")},
                {QStringLiteral("id"), QVariant::fromValue<quint64>(id)},
                {QStringLiteral("ok"), true},
                {QStringLiteral("result"),
                 QVariantMap{{QStringLiteral("echo"), args.value(QStringLiteral("x"))}}}});
        }
    };

    QSignalSpy callSpy(&core, &NosdCore::callReplied);
    jsEngine.evaluate(QStringLiteral("var __calls = [];"));
    const QJSValue callback = jsEngine.evaluate(QStringLiteral(
        "(ok, result, error) => { __calls.push({ ok: ok, result: result, error: error }); }"));
    QVERIFY(callback.isCallable());

    const quint64 id1 = core.call(
        QStringLiteral("test.echo"),
        QVariantMap{{QStringLiteral("value"), QStringLiteral("hi")},
                    {QStringLiteral("n"), 5},
                    {QStringLiteral("f"), 1.5}},
        callback);
    QCOMPARE(id1, quint64(1));
    QTRY_VERIFY_WITH_TIMEOUT(callSpy.count() == 1, 2000);
    {
        const QVariantMap callMsg = findCallMessage(mock, id1);
        QVERIFY(!callMsg.isEmpty());
        QCOMPARE(callMsg.value(QStringLiteral("id")).typeId(), int(QMetaType::LongLong));
        QCOMPARE(callMsg.value(QStringLiteral("method")).toString(), QStringLiteral("test.echo"));
        const QVariantMap args = callMsg.value(QStringLiteral("args")).toMap();
        QCOMPARE(args.value(QStringLiteral("value")).toString(), QStringLiteral("hi"));
        QCOMPARE(args.value(QStringLiteral("n")).toLongLong(), qint64(5));
        QCOMPARE(args.value(QStringLiteral("f")).toDouble(), 1.5);
    }
    QCOMPARE(callSpy.at(0).at(0).toULongLong(), quint64(1));
    QCOMPARE(callSpy.at(0).at(1).toBool(), true);
    QCOMPARE(callSpy.at(0).at(2).toMap().value(QStringLiteral("echo")).toString(),
             QStringLiteral("hi"));
    QCOMPARE(callSpy.at(0).at(2).toMap().value(QStringLiteral("n")).toLongLong(), qint64(5));
    QCOMPARE(callSpy.at(0).at(3).toString(), QString());
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls.length")).toInt() == 1);
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[0].ok")).toBool());
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[0].result.echo")).toString()
            == QStringLiteral("hi"));
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[0].error")).isNull());

    const quint64 id2 = core.call(QStringLiteral("test.echo"),
                                  QVariantMap{{QStringLiteral("n"), 7.0},
                                              {QStringLiteral("f"), 2.5}});
    QCOMPARE(id2, quint64(2));
    QTRY_VERIFY_WITH_TIMEOUT(callSpy.count() == 2, 2000);
    {
        const QVariantMap callMsg = findCallMessage(mock, id2);
        QVERIFY(!callMsg.isEmpty());
        const QVariantMap args = callMsg.value(QStringLiteral("args")).toMap();
        QCOMPARE(args.value(QStringLiteral("n")).typeId(), int(QMetaType::LongLong));
        QCOMPARE(args.value(QStringLiteral("n")).toLongLong(), qint64(7));
        QCOMPARE(args.value(QStringLiteral("f")).typeId(), int(QMetaType::Double));
        QCOMPARE(args.value(QStringLiteral("f")).toDouble(), 2.5);
    }

    const quint64 id3 = core.call(QStringLiteral("test.fail"), QVariantMap(), callback);
    QCOMPARE(id3, quint64(3));
    QTRY_VERIFY_WITH_TIMEOUT(callSpy.count() == 3, 2000);
    QCOMPARE(callSpy.at(2).at(0).toULongLong(), quint64(3));
    QCOMPARE(callSpy.at(2).at(1).toBool(), false);
    QVERIFY(callSpy.at(2).at(2).isNull());
    QCOMPARE(callSpy.at(2).at(3).toString(), QStringLiteral("boom"));
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[1].ok")).toBool() == false);
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[1].result")).isNull());
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[1].error")).toString()
            == QStringLiteral("boom"));

    const quint64 id4 = core.call(QStringLiteral("test.hang"), QVariantMap(), callback);
    QCOMPARE(id4, quint64(4));
    QTRY_VERIFY_WITH_TIMEOUT(!findCallMessage(mock, id4).isEmpty(), 2000);
    QCOMPARE(callSpy.count(), 3);

    const int messagesBeforeDrop = mock.messages.size();
    mock.dropClient();
    QTRY_VERIFY_WITH_TIMEOUT(callSpy.count() == 4, 2000);
    QCOMPARE(callSpy.at(3).at(0).toULongLong(), quint64(4));
    QCOMPARE(callSpy.at(3).at(1).toBool(), false);
    QVERIFY(callSpy.at(3).at(2).isNull());
    QCOMPARE(callSpy.at(3).at(3).toString(), QStringLiteral("disconnected"));
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[2].error")).toString()
            == QStringLiteral("disconnected"));
    QVERIFY(jsEngine.evaluate(QStringLiteral("__calls[2].result")).isNull());

    QTRY_VERIFY_WITH_TIMEOUT(mock.connectionCount() >= 2, 3000);
    QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 3000);
    QTRY_VERIFY_WITH_TIMEOUT(
        findTopicsIndex(mock, messagesBeforeDrop, QStringLiteral("sub"), QStringLiteral("sub.a"))
            >= 0,
        3000);
    {
        const QVariantMap &resub =
            mock.messages.at(findTopicsIndex(mock, messagesBeforeDrop, QStringLiteral("sub"),
                                             QStringLiteral("sub.a")));
        const QStringList topics = resub.value(QStringLiteral("topics")).toStringList();
        QVERIFY(topics.contains(QStringLiteral("sub.a")));
        QVERIFY(topics.contains(QStringLiteral("sub.b")));
    }

    const int callSpyCountBeforeLate = callSpy.count();
    QVERIFY(mock.send(QVariantMap{{QStringLiteral("type"), QStringLiteral("reply")},
                                  {QStringLiteral("id"), QVariant::fromValue<quint64>(id4)},
                                  {QStringLiteral("ok"), true},
                                  {QStringLiteral("result"),
                                   QVariantMap{{QStringLiteral("late"), true}}}}));
    QTest::qWait(50);
    QCOMPARE(callSpy.count(), callSpyCountBeforeLate);

    const int messagesBeforeReconnect = mock.messages.size();
    core.reconnect();
    QTRY_VERIFY_WITH_TIMEOUT(mock.connectionCount() >= 3, 3000);
    QTRY_VERIFY_WITH_TIMEOUT(core.connected(), 3000);
    QTRY_VERIFY_WITH_TIMEOUT(
        findTopicsIndex(mock, messagesBeforeReconnect, QStringLiteral("sub"),
                        QStringLiteral("sub.a"))
            >= 0,
        3000);

    // C++ 直接构造 NosdSubscription：析构自动退订
    {
        NosdSubscription temp;
        temp.setCore(&core);
        temp.setTopics(QStringList{QStringLiteral("cpp.topic")});
        QTRY_VERIFY_WITH_TIMEOUT(
            findTopicsIndex(mock, 0, QStringLiteral("sub"), QStringLiteral("cpp.topic")) >= 0,
            2000);
        QVERIFY(core.activeTopics().contains(QStringLiteral("cpp.topic")));
    }
    QTRY_VERIFY_WITH_TIMEOUT(
        findTopicsIndex(mock, 0, QStringLiteral("unsub"), QStringLiteral("cpp.topic")) >= 0,
        2000);
    QVERIFY(!core.activeTopics().contains(QStringLiteral("cpp.topic")));

    // 断连状态下的独立实例 call 立即失败
    NosdCore offline;
    QSignalSpy offlineSpy(&offline, &NosdCore::callReplied);
    const quint64 offlineId = offline.call(QStringLiteral("test.any"), QVariantMap());
    QCOMPARE(offlineId, quint64(1));
    QCOMPARE(offlineSpy.count(), 1);
    QCOMPARE(offlineSpy.at(0).at(0).toULongLong(), quint64(1));
    QCOMPARE(offlineSpy.at(0).at(1).toBool(), false);
    QVERIFY(offlineSpy.at(0).at(2).isNull());
    QCOMPARE(offlineSpy.at(0).at(3).toString(), QStringLiteral("disconnected"));

    // 连接失败时 lastError 被填充
    {
        NosdCore missing;
        QSignalSpy errorSpy(&missing, &NosdCore::lastErrorChanged);
        missing.setSocketPath(uniqueSocketPath());
        QTRY_VERIFY_WITH_TIMEOUT(!missing.lastError().isEmpty(), 2000);
        QVERIFY(errorSpy.count() >= 1);
    }
}

void TestTransportAndCore::subscriptionAndQmlPlugin()
{
    const QString path = uniqueSocketPath();
    MockDaemon mock;
    QVERIFY(mock.listen(path));

    QQmlEngine engine;
    engine.addImportPath(QStringLiteral(NOSD_BRIDGE_QML_DIR));
    QQmlComponent component(&engine);
    component.setData(R"qml(
import QtQml
import Nosd.Core 1.0

QtObject {
    id: root
    readonly property var core: NosdCore
    readonly property bool isConnected: NosdCore.connected
    readonly property string version: NosdCore.daemonVersion
    readonly property var state: NosdCore.stateMap("qml.state")
    readonly property var list: NosdCore.listModel("qml.list")
    readonly property string ssid: NosdCore.stateMap("qml.state").ssid || ""
    readonly property int rowCount: NosdCore.listModel("qml.list").count
    property bool callOk: false
    property var callValue: null
    property var callError: "unset"
    property var sub: NosdSubscription { topics: ["qml.topic"] }
    function doCall() {
        NosdCore.call("qml.ping", { x: 42 }, function(ok, result, error) {
            root.callOk = ok
            root.callValue = result ? result.echo : null
            root.callError = error === null ? "" : String(error)
        })
    }
}
)qml", QUrl(QStringLiteral("qrc:/nosd_core_test.qml")));
    QScopedPointer<QObject> root(component.create());
    QVERIFY2(root, qPrintable(component.errorString()));

    QObject *coreObj = root->property("core").value<QObject *>();
    QVERIFY(coreObj);
    QCOMPARE(QString::fromLatin1(coreObj->metaObject()->className()), QStringLiteral("NosdCore"));
    QVERIFY(!coreObj->property("connected").toBool());
    QVERIFY(!root->property("isConnected").toBool());
    QObject *stateObj = root->property("state").value<QObject *>();
    QObject *listObj = root->property("list").value<QObject *>();
    QVERIFY(stateObj);
    QVERIFY(listObj);

    auto activeTopics = [coreObj] {
        return coreObj->property("activeTopics").toStringList();
    };
    QVERIFY(coreObj->setProperty("socketPath", path));
    QCOMPARE(coreObj->property("socketPath").toString(), path);
    QTRY_VERIFY_WITH_TIMEOUT(coreObj->property("connected").toBool(), 2000);
    QTRY_VERIFY_WITH_TIMEOUT(root->property("version").toString() == mock.welcomeVersion, 2000);
    QVERIFY(root->property("isConnected").toBool());

    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, 0, QStringLiteral("sub"), QStringList{QStringLiteral("qml.topic")}),
        2000);
    QCOMPARE(activeTopics(), QStringList{QStringLiteral("qml.topic")});

    QVERIFY(mock.send(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("snapshot")},
        {QStringLiteral("topic"), QStringLiteral("qml.state")},
        {QStringLiteral("rev"), QVariant::fromValue<quint64>(1)},
        {QStringLiteral("state"), QVariantMap{{QStringLiteral("ssid"), QStringLiteral("qml-net")}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(root->property("ssid").toString() == QStringLiteral("qml-net"), 2000);
    QVERIFY(mock.send(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("patch")},
        {QStringLiteral("topic"), QStringLiteral("qml.state")},
        {QStringLiteral("rev"), QVariant::fromValue<quint64>(2)},
        {QStringLiteral("fields"), QVariantMap{{QStringLiteral("ssid"), QStringLiteral("qml-net2")}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(root->property("ssid").toString() == QStringLiteral("qml-net2"), 2000);

    QVERIFY(mock.send(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("snapshot")},
        {QStringLiteral("topic"), QStringLiteral("qml.list")},
        {QStringLiteral("rev"), QVariant::fromValue<quint64>(1)},
        {QStringLiteral("state"),
         QVariantMap{{QStringLiteral("rows"),
                      QVariantList{QVariantMap{{QStringLiteral("key"), QStringLiteral("a")}},
                                   QVariantMap{{QStringLiteral("key"), QStringLiteral("b")}}}}}}}));
    QTRY_VERIFY_WITH_TIMEOUT(root->property("rowCount").toInt() == 2, 2000);

    mock.onMessage = [&mock](const QVariantMap &msg) {
        if (msg.value(QStringLiteral("type")).toString() != QLatin1String("call"))
            return;
        if (msg.value(QStringLiteral("method")).toString() == QLatin1String("qml.ping")) {
            const QVariantMap args = msg.value(QStringLiteral("args")).toMap();
            mock.send(QVariantMap{
                {QStringLiteral("type"), QStringLiteral("reply")},
                {QStringLiteral("id"), msg.value(QStringLiteral("id"))},
                {QStringLiteral("ok"), true},
                {QStringLiteral("result"),
                 QVariantMap{{QStringLiteral("echo"), args.value(QStringLiteral("x"))}}}});
        }
    };
    QVERIFY(QMetaObject::invokeMethod(root.data(), "doCall"));
    QTRY_VERIFY_WITH_TIMEOUT(root->property("callOk").toBool(), 2000);
    QCOMPARE(root->property("callValue").toInt(), 42);
    QCOMPARE(root->property("callError").toString(), QString());

    QObject *subObj = root->property("sub").value<QObject *>();
    QVERIFY(subObj);
    QCOMPARE(QString::fromLatin1(subObj->metaObject()->className()), QStringLiteral("NosdSubscription"));
    QCOMPARE(subObj->property("topics").toStringList(), QStringList{QStringLiteral("qml.topic")});
    QVERIFY(subObj->property("active").toBool());

    int msgStart = mock.messages.size();
    QVERIFY(subObj->setProperty("topics",
                                QStringList{QStringLiteral("qml.topic"), QStringLiteral("qml.extra")}));
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, msgStart, QStringLiteral("sub"), QStringList{QStringLiteral("qml.extra")}),
        2000);
    QCOMPARE(activeTopics(), (QStringList{QStringLiteral("qml.extra"), QStringLiteral("qml.topic")}));

    msgStart = mock.messages.size();
    QVERIFY(subObj->setProperty("topics", QStringList{QStringLiteral("qml.extra")}));
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, msgStart, QStringLiteral("unsub"), QStringList{QStringLiteral("qml.topic")}),
        2000);
    QCOMPARE(activeTopics(), QStringList{QStringLiteral("qml.extra")});

    msgStart = mock.messages.size();
    QVERIFY(subObj->setProperty("active", false));
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, msgStart, QStringLiteral("unsub"), QStringList{QStringLiteral("qml.extra")}),
        2000);
    QVERIFY(activeTopics().isEmpty());

    msgStart = mock.messages.size();
    QVERIFY(subObj->setProperty("active", true));
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, msgStart, QStringLiteral("sub"), QStringList{QStringLiteral("qml.extra")}),
        2000);
    QCOMPARE(activeTopics(), QStringList{QStringLiteral("qml.extra")});

    // QML 动态创建 NosdSubscription，销毁对象自动退订
    QQmlComponent subComponent(&engine);
    subComponent.setData(R"qml(
import QtQml
import Nosd.Core 1.0
NosdSubscription { topics: ["dyn.topic"] }
)qml", QUrl(QStringLiteral("qrc:/nosd_sub_test.qml")));
    QScopedPointer<QObject> dyn(subComponent.create());
    QVERIFY2(dyn, qPrintable(subComponent.errorString()));
    QTRY_VERIFY_WITH_TIMEOUT(activeTopics().contains(QStringLiteral("dyn.topic")), 2000);
    msgStart = mock.messages.size();
    dyn.reset();
    QTRY_VERIFY_WITH_TIMEOUT(
        hasTopicsMessage(mock, msgStart, QStringLiteral("unsub"), QStringList{QStringLiteral("dyn.topic")}),
        2000);
    QVERIFY(!activeTopics().contains(QStringLiteral("dyn.topic")));
}

void TestTransportAndCore::socketPathResolution()
{
    const QByteArray oldRuntime = qgetenv("XDG_RUNTIME_DIR");
    const QByteArray oldEnv = qgetenv("NOSD_DAEMON_SOCKET");
    const QString runtimeDir = uniqueSocketPath() + QStringLiteral(".run");
    qputenv("XDG_RUNTIME_DIR", runtimeDir.toUtf8());
    qunsetenv("NOSD_DAEMON_SOCKET");

    NosdTransport transport;
    transport.setAutoReconnect(false);
    QCOMPARE(transport.socketPath(), runtimeDir + QStringLiteral("/nosdshell/daemon.sock"));

    const QString envPath = uniqueSocketPath();
    qputenv("NOSD_DAEMON_SOCKET", envPath.toUtf8());
    QCOMPARE(transport.socketPath(), envPath);

    const QString explicitPath = uniqueSocketPath();
    transport.setSocketPath(explicitPath);
    QCOMPARE(transport.socketPath(), explicitPath);

    transport.setSocketPath(QString());
    QCOMPARE(transport.socketPath(), envPath);

    qunsetenv("NOSD_DAEMON_SOCKET");
    if (oldRuntime.isEmpty())
        qunsetenv("XDG_RUNTIME_DIR");
    else
        qputenv("XDG_RUNTIME_DIR", oldRuntime);
    if (oldEnv.isEmpty())
        qunsetenv("NOSD_DAEMON_SOCKET");
    else
        qputenv("NOSD_DAEMON_SOCKET", oldEnv);
}

void TestTransportAndCore::ringSeriesAndSpectrum()
{
    NosdRingSeries series;
    QCOMPARE(series.capacity(), 60);
    QCOMPARE(series.count(), 0);
    QCOMPARE(series.revision(), quint64(0));
    for (int i = 0; i < 65; ++i)
        series.push(double(i));
    QCOMPARE(series.count(), 60);
    QCOMPARE(series.latest(), 64.0);
    QCOMPARE(series.min(), 5.0);
    QCOMPARE(series.max(), 64.0);
    QCOMPARE(series.values().size(), 60);
    QCOMPARE(series.values().first().toDouble(), 5.0);
    QCOMPARE(series.values().last().toDouble(), 64.0);
    QCOMPARE(series.revision(), quint64(65));

    series.setCapacity(3);
    QCOMPARE(series.capacity(), 3);
    QCOMPARE(series.count(), 3);
    QCOMPARE(series.values(), (QVariantList{62.0, 63.0, 64.0}));
    series.push(100.0);
    QCOMPARE(series.values(), (QVariantList{63.0, 64.0, 100.0}));
    QCOMPARE(series.latest(), 100.0);

    series.setValues(QVariantList{1.5, QStringLiteral("bad"), -2.0, 3.0});
    QCOMPARE(series.count(), 3);
    QCOMPARE(series.values(), (QVariantList{1.5, -2.0, 3.0}));
    QCOMPARE(series.min(), -2.0);
    QCOMPARE(series.max(), 3.0);
    QCOMPARE(series.latest(), 3.0);

    const quint64 revisionBeforeClear = series.revision();
    series.clear();
    QCOMPARE(series.count(), 0);
    QVERIFY(series.values().isEmpty());
    QCOMPARE(series.latest(), 0.0);
    QVERIFY(series.revision() > revisionBeforeClear);

    NosdSpectrum spectrum;
    QCOMPARE(spectrum.barCount(), 0);
    QVERIFY(!spectrum.active());
    QByteArray bytes(8, '\0');
    auto putFloat = [&bytes](int index, float f) {
        quint32 bits = 0;
        std::memcpy(&bits, &f, sizeof bits);
        for (int i = 0; i < 4; ++i)
            bytes[index * 4 + i] = char((bits >> (8 * i)) & 0xff);
    };
    putFloat(0, 0.5f);
    putFloat(1, 0.25f);
    spectrum.setFromVariant(bytes);
    QCOMPARE(spectrum.barCount(), 2);
    QVERIFY(spectrum.active());
    QCOMPARE(spectrum.bars().at(0).toDouble(), 0.5);
    QCOMPARE(spectrum.bars().at(1).toDouble(), 0.25);
    const quint64 spectrumRevision = spectrum.revision();
    spectrum.setFromVariant(QVariantList{1.0, 2.0, 3.0});
    QCOMPARE(spectrum.barCount(), 3);
    QCOMPARE(spectrum.bars().at(2).toDouble(), 3.0);
    QVERIFY(spectrum.revision() > spectrumRevision);
    spectrum.clear();
    QCOMPARE(spectrum.barCount(), 0);
    QVERIFY(!spectrum.active());
}

QTEST_MAIN(TestTransportAndCore)
#include "test_transport_and_core.moc"
