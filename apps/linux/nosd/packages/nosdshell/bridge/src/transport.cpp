#include "transport.hpp"

#include "cbor_codec.hpp"

#include <QCoreApplication>
#include <QLocalSocket>
#include <QMetaType>
#include <QTimer>

NosdTransport::NosdTransport(QObject *parent)
    : QObject(parent)
    , m_socket(new QLocalSocket(this))
    , m_reconnectTimer(new QTimer(this))
{
    m_reconnectTimer->setSingleShot(true);
    connect(m_socket, &QLocalSocket::connected, this, &NosdTransport::handleConnected);
    connect(m_socket, &QLocalSocket::disconnected, this, &NosdTransport::handleDisconnected);
    connect(m_socket, &QLocalSocket::readyRead, this, &NosdTransport::handleReadyRead);
    connect(m_socket, &QLocalSocket::errorOccurred, this, [this](QLocalSocket::LocalSocketError) {
        handleError();
    });
    connect(m_reconnectTimer, &QTimer::timeout, this, &NosdTransport::handleReconnectTimeout);
}

NosdTransport::~NosdTransport() = default;

QString NosdTransport::socketPath() const
{
    if (!m_explicitPath.isEmpty())
        return m_explicitPath;
    const QString env = qEnvironmentVariable("NOSD_DAEMON_SOCKET");
    if (!env.isEmpty())
        return env;
    const QString runtimeDir = qEnvironmentVariable("XDG_RUNTIME_DIR");
    if (!runtimeDir.isEmpty())
        return runtimeDir + QStringLiteral("/nosdshell/daemon.sock");
    return QStringLiteral("/tmp/nosdshell/daemon.sock");
}

void NosdTransport::setSocketPath(const QString &path)
{
    if (m_explicitPath == path)
        return;
    m_explicitPath = path;
    if (m_autoReconnect || m_socketOpen || m_connecting || m_connected)
        reconnect();
}

void NosdTransport::setAutoReconnect(bool enabled)
{
    if (m_autoReconnect == enabled)
        return;
    m_autoReconnect = enabled;
    if (!enabled) {
        m_reconnectTimer->stop();
        return;
    }
    if (!m_socketOpen && !m_connecting && !m_connected && !m_manualDisconnect) {
        m_backoffMs = 100;
        connectToDaemon();
    }
}

void NosdTransport::connectToDaemon()
{
    if (m_connecting || m_connected || m_socketOpen
        || m_socket->state() != QLocalSocket::UnconnectedState)
        return;
    m_manualDisconnect = false;
    const QString path = socketPath();
    if (path.isEmpty()) {
        emit errorOccurred(QStringLiteral("daemon socket path is empty"));
        scheduleReconnect();
        return;
    }
    m_welcomed = false;
    m_buffer.clear();
    setConnecting(true);
    m_socket->connectToServer(path);
}

void NosdTransport::disconnectFromDaemon()
{
    m_manualDisconnect = true;
    m_reconnectTimer->stop();
    m_suppressSocketSignals = true;
    if (m_socket->state() != QLocalSocket::UnconnectedState)
        m_socket->abort();
    m_suppressSocketSignals = false;
    const bool wasActive = m_socketOpen || m_connecting || m_connected;
    dropConnection();
    if (wasActive)
        emit disconnected();
}

void NosdTransport::reconnect()
{
    m_manualDisconnect = false;
    m_reconnectTimer->stop();
    m_backoffMs = 100;
    m_suppressSocketSignals = true;
    if (m_socket->state() != QLocalSocket::UnconnectedState)
        m_socket->abort();
    m_suppressSocketSignals = false;
    const bool wasActive = m_socketOpen || m_connecting || m_connected;
    dropConnection();
    if (wasActive)
        emit disconnected();
    connectToDaemon();
}

bool NosdTransport::send(const QVariantMap &message)
{
    if (!m_connected)
        return false;
    return writeMessage(message, nullptr);
}

bool NosdTransport::writeMessage(const QVariantMap &message, QString *error)
{
    if (m_socket->state() != QLocalSocket::ConnectedState) {
        if (error)
            *error = QStringLiteral("not connected");
        return false;
    }
    QString encodeError;
    const QByteArray frame = encodeFrame(message, &encodeError);
    if (frame.isEmpty()) {
        if (error)
            *error = encodeError;
        return false;
    }
    if (m_socket->write(frame) != frame.size()) {
        if (error)
            *error = m_socket->errorString();
        return false;
    }
    m_socket->flush();
    return true;
}

void NosdTransport::handleConnected()
{
    if (m_suppressSocketSignals)
        return;
    m_socketOpen = true;
    m_buffer.clear();
    QVariantMap hello;
    hello.insert(QStringLiteral("type"), QStringLiteral("hello"));
    hello.insert(QStringLiteral("proto"), QVariant::fromValue<quint64>(1));
    hello.insert(QStringLiteral("client"), QStringLiteral("shell"));
    hello.insert(QStringLiteral("pid"),
                 QVariant::fromValue<quint64>(quint64(QCoreApplication::applicationPid())));
    QString error;
    if (!writeMessage(hello, &error))
        handleProtocolError(QStringLiteral("failed to send hello: %1").arg(error));
}

void NosdTransport::handleDisconnected()
{
    if (m_suppressSocketSignals)
        return;
    if (!(m_socketOpen || m_connecting || m_connected))
        return;
    dropConnection();
    emit disconnected();
    if (m_autoReconnect && !m_manualDisconnect)
        scheduleReconnect();
}

void NosdTransport::handleError()
{
    if (m_suppressSocketSignals)
        return;
    emit errorOccurred(m_socket->errorString());
    // Qt 6.12 can emit errorOccurred(ServerNotFoundError) synchronously while
    // the socket is still in ConnectingState.  Any non-connected socket must
    // leave the pending state, otherwise m_connecting sticks true forever and
    // the auto-reconnect timer never starts again.
    if (m_socket->state() != QLocalSocket::ConnectedState
        && (m_socketOpen || m_connecting || m_connected)) {
        m_suppressSocketSignals = true;
        m_socket->abort();
        m_suppressSocketSignals = false;
        dropConnection();
        emit disconnected();
        if (m_autoReconnect && !m_manualDisconnect)
            scheduleReconnect();
    }
}

void NosdTransport::handleReadyRead()
{
    m_buffer.append(m_socket->readAll());
    processBuffer();
}

void NosdTransport::processBuffer()
{
    while (m_socketOpen) {
        if (m_buffer.size() < 4)
            return;
        const auto *h = reinterpret_cast<const uchar *>(m_buffer.constData());
        const quint32 len = quint32(h[0]) | (quint32(h[1]) << 8) | (quint32(h[2]) << 16)
            | (quint32(h[3]) << 24);
        if (len == 0 || len > kNosdMaxFrameLen) {
            handleProtocolError(QStringLiteral("invalid frame length: %1").arg(len));
            return;
        }
        if (m_buffer.size() < 4 + qsizetype(len))
            return;
        const QByteArray payload = m_buffer.mid(4, qsizetype(len));
        m_buffer.remove(0, 4 + qsizetype(len));

        QVariant decoded;
        QString error;
        if (!decodeFramePayload(payload, decoded, &error)) {
            handleProtocolError(QStringLiteral("invalid frame payload: %1").arg(error));
            return;
        }
        if (decoded.typeId() != QMetaType::QVariantMap) {
            handleProtocolError(QStringLiteral("frame payload is not a CBOR map"));
            return;
        }
        const QVariantMap message = decoded.toMap();
        if (message.value(QStringLiteral("type")).toString() == QLatin1String("welcome")) {
            if (!m_welcomed) {
                m_welcomed = true;
                m_backoffMs = 100;
                setConnecting(false);
                setConnected(true);
                emit welcomed(message.value(QStringLiteral("version")).toString(),
                              message.value(QStringLiteral("capabilities")));
            }
        } else {
            emit messageReceived(message);
        }
    }
}

void NosdTransport::handleProtocolError(const QString &error)
{
    emit errorOccurred(error);
    m_suppressSocketSignals = true;
    if (m_socket->state() != QLocalSocket::UnconnectedState)
        m_socket->abort();
    m_suppressSocketSignals = false;
    const bool wasActive = m_socketOpen || m_connecting || m_connected;
    dropConnection();
    if (wasActive)
        emit disconnected();
    if (m_autoReconnect && !m_manualDisconnect)
        scheduleReconnect();
}

void NosdTransport::handleReconnectTimeout()
{
    connectToDaemon();
}

void NosdTransport::dropConnection()
{
    m_buffer.clear();
    m_socketOpen = false;
    m_welcomed = false;
    setConnecting(false);
    setConnected(false);
}

void NosdTransport::scheduleReconnect()
{
    if (!m_autoReconnect || m_manualDisconnect || m_reconnectTimer->isActive())
        return;
    m_reconnectTimer->start(m_backoffMs);
    m_backoffMs = qMin(m_backoffMs * 2, 3000);
}

void NosdTransport::setConnecting(bool value)
{
    if (m_connecting == value)
        return;
    m_connecting = value;
    emit connectingChanged(value);
}

void NosdTransport::setConnected(bool value)
{
    if (m_connected == value)
        return;
    m_connected = value;
    emit connectedChanged(value);
}
