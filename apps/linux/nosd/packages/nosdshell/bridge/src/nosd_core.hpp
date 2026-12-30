#pragma once

#include <QHash>
#include <QJSValue>
#include <QMap>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVariant>
#include <QVariantList>
#include <QVariantMap>

class NosdTopicState;
class NosdListModel;
class NosdRingSeries;
class QQmlPropertyMap;
class NosdTransport;

class NosdCore : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool connected READ connected NOTIFY connectedChanged)
    Q_PROPERTY(bool connecting READ connecting NOTIFY connectingChanged)
    Q_PROPERTY(QString socketPath READ socketPath WRITE setSocketPath NOTIFY socketPathChanged)
    Q_PROPERTY(QString daemonVersion READ daemonVersion NOTIFY daemonVersionChanged)
    Q_PROPERTY(QVariantList capabilities READ capabilities NOTIFY capabilitiesChanged)
    Q_PROPERTY(QString lastError READ lastError NOTIFY lastErrorChanged)
    Q_PROPERTY(QStringList activeTopics READ activeTopics NOTIFY activeTopicsChanged)
public:
    explicit NosdCore(QObject *parent = nullptr);
    ~NosdCore() override;

    bool connected() const;
    bool connecting() const;
    QString socketPath() const;
    void setSocketPath(const QString &path);
    QString daemonVersion() const { return m_daemonVersion; }
    QVariantList capabilities() const { return m_capabilities; }
    QString lastError() const { return m_lastError; }
    QStringList activeTopics() const;

    Q_INVOKABLE NosdTopicState *topic(const QString &name);
    Q_INVOKABLE NosdListModel *listModel(const QString &topicName);
    Q_INVOKABLE QQmlPropertyMap *stateMap(const QString &topicName);
    Q_INVOKABLE NosdRingSeries *ringSeries(const QString &topicName);
    Q_INVOKABLE void acquireTopics(const QStringList &topics);
    Q_INVOKABLE void releaseTopics(const QStringList &topics);
    Q_INVOKABLE quint64 call(const QString &method, const QVariantMap &args = QVariantMap(),
                             const QJSValue &callback = QJSValue());
    Q_INVOKABLE void reconnect();

signals:
    void connectedChanged();
    void connectingChanged();
    void socketPathChanged();
    void daemonVersionChanged();
    void capabilitiesChanged();
    void lastErrorChanged();
    void activeTopicsChanged();
    void eventReceived(const QString &topic, const QString &name, const QVariant &payload);
    void callReplied(quint64 id, bool ok, const QVariant &result, const QString &error);

private:
    void handleWelcomed(const QString &version, const QVariant &capabilities);
    void handleMessage(const QVariantMap &message);
    void handleTransportError(const QString &error);
    void handleDisconnected();
    void handleReply(const QVariantMap &message);
    void dispatchReply(quint64 id, bool ok, const QVariant &result, const QString &error,
                       const QJSValue &callback);
    void sendTopics(const QString &type, const QStringList &topics);
    void setLastError(const QString &error);

    NosdTransport *m_transport = nullptr;
    QHash<QString, NosdTopicState *> m_topics;
    QMap<QString, int> m_topicRefs;
    QHash<quint64, QJSValue> m_pendingCalls;
    quint64 m_nextCallId = 0;
    QString m_daemonVersion;
    QVariantList m_capabilities;
    QString m_lastError;
};
