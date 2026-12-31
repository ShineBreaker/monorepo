#pragma once

#include <QByteArray>
#include <QObject>
#include <QString>
#include <QVariant>
#include <QVariantMap>

class QLocalSocket;
class QTimer;

class NosdTransport : public QObject
{
    Q_OBJECT
public:
    explicit NosdTransport(QObject *parent = nullptr);
    ~NosdTransport() override;

    bool connected() const { return m_connected; }
    bool connecting() const { return m_connecting; }
    bool autoReconnect() const { return m_autoReconnect; }
    QString socketPath() const;
    QString explicitSocketPath() const { return m_explicitPath; }

    void setSocketPath(const QString &path);
    void setAutoReconnect(bool enabled);
    void connectToDaemon();
    void disconnectFromDaemon();
    void reconnect();
    bool send(const QVariantMap &message);

signals:
    void connectedChanged(bool connected);
    void connectingChanged(bool connecting);
    void welcomed(const QString &version, const QVariant &capabilities);
    void messageReceived(const QVariantMap &message);
    void errorOccurred(const QString &error);
    void disconnected();

private:
    void handleConnected();
    void handleDisconnected();
    void handleError();
    void handleReadyRead();
    void handleReconnectTimeout();
    void processBuffer();
    void handleProtocolError(const QString &error);
    void dropConnection();
    void scheduleReconnect();
    bool writeMessage(const QVariantMap &message, QString *error);
    void setConnecting(bool value);
    void setConnected(bool value);

    QLocalSocket *m_socket = nullptr;
    QTimer *m_reconnectTimer = nullptr;
    QByteArray m_buffer;
    QString m_explicitPath;
    bool m_autoReconnect = true;
    bool m_manualDisconnect = false;
    bool m_suppressSocketSignals = false;
    bool m_socketOpen = false;
    bool m_connecting = false;
    bool m_connected = false;
    bool m_welcomed = false;
    int m_backoffMs = 100;
};
