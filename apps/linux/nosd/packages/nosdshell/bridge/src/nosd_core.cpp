#include "nosd_core.hpp"

#include "domain_object.hpp"
#include "list_model.hpp"
#include "transport.hpp"

#include <QJSEngine>
#include <QMetaType>
#include <QQmlPropertyMap>

#include <cmath>
#include <utility>

namespace {

QVariant normalizeArg(const QVariant &value)
{
    switch (value.typeId()) {
    case QMetaType::Double: {
        const double d = value.toDouble();
        if (std::isfinite(d) && std::trunc(d) == d && d >= -9007199254740992.0
            && d <= 9007199254740992.0)
            return QVariant::fromValue<qint64>(qint64(d));
        return value;
    }
    case QMetaType::QVariantList: {
        const QVariantList in = value.toList();
        QVariantList out;
        out.reserve(in.size());
        for (const QVariant &item : in)
            out.append(normalizeArg(item));
        return out;
    }
    case QMetaType::QVariantMap: {
        const QVariantMap in = value.toMap();
        QVariantMap out;
        for (auto it = in.cbegin(); it != in.cend(); ++it)
            out.insert(it.key(), normalizeArg(it.value()));
        return out;
    }
    default:
        return value;
    }
}

} // namespace

NosdCore::NosdCore(QObject *parent)
    : QObject(parent)
    , m_transport(new NosdTransport(this))
{
    connect(m_transport, &NosdTransport::welcomed, this, &NosdCore::handleWelcomed);
    connect(m_transport, &NosdTransport::messageReceived, this, &NosdCore::handleMessage);
    connect(m_transport, &NosdTransport::errorOccurred, this, &NosdCore::handleTransportError);
    connect(m_transport, &NosdTransport::disconnected, this, &NosdCore::handleDisconnected);
    connect(m_transport, &NosdTransport::connectedChanged, this, [this](bool) {
        emit connectedChanged();
    });
    connect(m_transport, &NosdTransport::connectingChanged, this, [this](bool) {
        emit connectingChanged();
    });
    QMetaObject::invokeMethod(this, [this]() { m_transport->connectToDaemon(); },
                              Qt::QueuedConnection);
}

NosdCore::~NosdCore() = default;

bool NosdCore::connected() const
{
    return m_transport->connected();
}

bool NosdCore::connecting() const
{
    return m_transport->connecting();
}

QString NosdCore::socketPath() const
{
    return m_transport->socketPath();
}

void NosdCore::setSocketPath(const QString &path)
{
    const QString before = m_transport->socketPath();
    m_transport->setSocketPath(path);
    if (m_transport->socketPath() != before)
        emit socketPathChanged();
}

QStringList NosdCore::activeTopics() const
{
    return m_topicRefs.keys();
}

NosdTopicState *NosdCore::topic(const QString &name)
{
    const auto it = m_topics.constFind(name);
    if (it != m_topics.constEnd())
        return it.value();
    auto *state = new NosdTopicState(name, this);
    m_topics.insert(name, state);
    return state;
}

NosdListModel *NosdCore::listModel(const QString &topicName)
{
    return topic(topicName)->list();
}

QQmlPropertyMap *NosdCore::stateMap(const QString &topicName)
{
    return topic(topicName)->data();
}

NosdRingSeries *NosdCore::ringSeries(const QString &topicName)
{
    return topic(topicName)->series();
}

void NosdCore::acquireTopics(const QStringList &topics)
{
    const QStringList before = m_topicRefs.keys();
    QStringList added;
    for (const QString &name : topics) {
        if (name.isEmpty())
            continue;
        const int current = m_topicRefs.value(name, 0);
        if (current == 0)
            added.append(name);
        m_topicRefs.insert(name, current + 1);
    }
    if (m_topicRefs.keys() != before)
        emit activeTopicsChanged();
    if (!added.isEmpty() && m_transport->connected())
        sendTopics(QStringLiteral("sub"), added);
}

void NosdCore::releaseTopics(const QStringList &topics)
{
    const QStringList before = m_topicRefs.keys();
    QStringList removed;
    for (const QString &name : topics) {
        auto it = m_topicRefs.find(name);
        if (it == m_topicRefs.end())
            continue;
        if (it.value() <= 1) {
            removed.append(name);
            m_topicRefs.erase(it);
        } else {
            --it.value();
        }
    }
    if (m_topicRefs.keys() != before)
        emit activeTopicsChanged();
    if (!removed.isEmpty() && m_transport->connected())
        sendTopics(QStringLiteral("unsub"), removed);
}

void NosdCore::sendTopics(const QString &type, const QStringList &topics)
{
    if (topics.isEmpty())
        return;
    QVariantMap message;
    message.insert(QStringLiteral("type"), type);
    message.insert(QStringLiteral("topics"), topics);
    m_transport->send(message);
}

quint64 NosdCore::call(const QString &method, const QVariantMap &args, const QJSValue &callback)
{
    const quint64 id = ++m_nextCallId;
    if (!m_transport->connected()) {
        dispatchReply(id, false, QVariant(), QStringLiteral("disconnected"), callback);
        return id;
    }
    QVariantMap normalized;
    for (auto it = args.cbegin(); it != args.cend(); ++it)
        normalized.insert(it.key(), normalizeArg(it.value()));

    QVariantMap message;
    message.insert(QStringLiteral("type"), QStringLiteral("call"));
    message.insert(QStringLiteral("id"), QVariant::fromValue<quint64>(id));
    message.insert(QStringLiteral("method"), method);
    message.insert(QStringLiteral("args"), normalized);

    m_pendingCalls.insert(id, callback);
    if (!m_transport->send(message)) {
        m_pendingCalls.remove(id);
        dispatchReply(id, false, QVariant(), QStringLiteral("disconnected"), callback);
    }
    return id;
}

void NosdCore::reconnect()
{
    m_transport->reconnect();
}

void NosdCore::handleWelcomed(const QString &version, const QVariant &capabilities)
{
    if (m_daemonVersion != version) {
        m_daemonVersion = version;
        emit daemonVersionChanged();
    }
    QVariantList caps;
    if (capabilities.typeId() == QMetaType::QVariantList)
        caps = capabilities.toList();
    else if (capabilities.isValid())
        caps.append(capabilities);
    if (caps != m_capabilities) {
        m_capabilities = caps;
        emit capabilitiesChanged();
    }
    setLastError(QString());

    QStringList topics;
    for (auto it = m_topicRefs.cbegin(); it != m_topicRefs.cend(); ++it) {
        if (it.value() > 0)
            topics.append(it.key());
    }
    if (!topics.isEmpty())
        sendTopics(QStringLiteral("sub"), topics);
}

void NosdCore::handleMessage(const QVariantMap &message)
{
    const QString type = message.value(QStringLiteral("type")).toString();
    if (type == QLatin1String("snapshot")) {
        const QString name = message.value(QStringLiteral("topic")).toString();
        if (!name.isEmpty())
            topic(name)->applySnapshot(message.value(QStringLiteral("rev")).toULongLong(),
                                       message.value(QStringLiteral("state")).toMap());
    } else if (type == QLatin1String("patch")) {
        const QString name = message.value(QStringLiteral("topic")).toString();
        if (!name.isEmpty())
            topic(name)->applyPatch(message.value(QStringLiteral("rev")).toULongLong(),
                                    message.value(QStringLiteral("fields")).toMap());
    } else if (type == QLatin1String("list_delta")) {
        const QString name = message.value(QStringLiteral("topic")).toString();
        if (!name.isEmpty())
            topic(name)->applyListDelta(message.value(QStringLiteral("rev")).toULongLong(),
                                        message.value(QStringLiteral("ops")).toList());
    } else if (type == QLatin1String("event")) {
        const QString name = message.value(QStringLiteral("topic")).toString();
        const QString eventName = message.value(QStringLiteral("name")).toString();
        const QVariant payload = message.value(QStringLiteral("payload"));
        emit eventReceived(name, eventName, payload);
        if (!name.isEmpty())
            topic(name)->deliverEvent(eventName, payload);
    } else if (type == QLatin1String("reply")) {
        handleReply(message);
    }
}

void NosdCore::handleReply(const QVariantMap &message)
{
    const quint64 id = message.value(QStringLiteral("id")).toULongLong();
    const auto it = m_pendingCalls.constFind(id);
    if (it == m_pendingCalls.constEnd())
        return;
    const QJSValue callback = it.value();
    m_pendingCalls.erase(it);

    const bool ok = message.value(QStringLiteral("ok")).toBool();
    const QVariant result = message.contains(QStringLiteral("result"))
        ? message.value(QStringLiteral("result"))
        : QVariant();
    const QString error = message.contains(QStringLiteral("error"))
        ? message.value(QStringLiteral("error")).toString()
        : QString();
    dispatchReply(id, ok, result, error, callback);
}

void NosdCore::dispatchReply(quint64 id, bool ok, const QVariant &result, const QString &error,
                             const QJSValue &callback)
{
    if (callback.isCallable()) {
        QJSEngine *engine = qjsEngine(this);
        if (!engine)
            engine = qobject_cast<QJSEngine *>(parent());
        QJSValueList args;
        args << QJSValue(ok);
        if (result.isValid() && engine)
            args << engine->toScriptValue(result);
        else if (result.isValid())
            args << QJSValue(result.toString());
        else
            args << QJSValue(QJSValue::NullValue);
        args << (error.isEmpty() ? QJSValue(QJSValue::NullValue) : QJSValue(error));
        callback.call(args);
    }
    emit callReplied(id, ok, result, error);
}

void NosdCore::handleTransportError(const QString &error)
{
    setLastError(error);
}

void NosdCore::handleDisconnected()
{
    const auto pending = std::exchange(m_pendingCalls, {});
    for (auto it = pending.cbegin(); it != pending.cend(); ++it) {
        dispatchReply(it.key(), false, QVariant(), QStringLiteral("disconnected"), it.value());
    }
}

void NosdCore::setLastError(const QString &error)
{
    if (m_lastError == error)
        return;
    m_lastError = error;
    emit lastErrorChanged();
}
