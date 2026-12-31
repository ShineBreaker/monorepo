#include "domain_object.hpp"

#include <QMetaType>

namespace {

bool isSpecialField(const QString &key)
{
    return key == QLatin1String("rows") || key == QLatin1String("bars")
        || key == QLatin1String("samples");
}

} // namespace

NosdTopicState::NosdTopicState(const QString &topic, QObject *parent)
    : QObject(parent)
    , m_topic(topic)
    , m_data(QQmlPropertyMap::create(this))
    , m_list(new NosdListModel(this))
    , m_series(new NosdRingSeries(this))
    , m_spectrum(new NosdSpectrum(this))
{
}

void NosdTopicState::publish(quint64 rev, bool notifySameRev)
{
    // 字段和列表都已经落地才走到这里：QML 在 onRevChanged/onReadyChanged 回调里
    // 同步读取 data/list（见 Modules/Bar/Widgets/Taskbar.qml:561），必须看到本帧。
    // rev 与 ready 在同一批写入，两个回调里读到的取值才互相一致。
    const bool revNeedsNotify = notifySameRev || m_rev != rev;
    const bool readyNeedsNotify = !m_ready;
    m_rev = rev;
    m_ready = true;
    if (revNeedsNotify)
        emit revChanged();
    if (readyNeedsNotify)
        emit readyChanged();
}

void NosdTopicState::updateScalar(const QString &key, const QVariant &value)
{
    if (m_dataKeys.contains(key) && m_data->value(key) == value)
        return;
    m_data->insert(key, value);
}

void NosdTopicState::applySpecial(const QVariantMap &fields, bool snapshot)
{
    if (fields.contains(QStringLiteral("rows"))) {
        const QVariant value = fields.value(QStringLiteral("rows"));
        m_list->applySnapshotRows(value.typeId() == QMetaType::QVariantList ? value.toList()
                                                                           : QVariantList());
    } else if (snapshot && m_list->rowCount() > 0) {
        m_list->applySnapshotRows({});
    }

    if (fields.contains(QStringLiteral("bars"))) {
        m_spectrum->setFromVariant(fields.value(QStringLiteral("bars")));
    } else if (snapshot && m_spectrum->barCount() > 0) {
        m_spectrum->clear();
    }

    if (fields.contains(QStringLiteral("samples"))) {
        const QVariant value = fields.value(QStringLiteral("samples"));
        if (value.typeId() == QMetaType::QVariantList || value.canConvert<QVariantList>())
            m_series->setValues(value.toList());
        else
            m_series->clear();
    } else if (snapshot && m_series->count() > 0) {
        m_series->clear();
    }
}

void NosdTopicState::applySnapshot(quint64 rev, const QVariantMap &state)
{
    applySpecial(state, true);

    QSet<QString> nextKeys;
    for (auto it = state.cbegin(); it != state.cend(); ++it) {
        if (isSpecialField(it.key()))
            continue;
        nextKeys.insert(it.key());
        updateScalar(it.key(), it.value());
    }
    for (const QString &key : std::as_const(m_dataKeys)) {
        if (!nextKeys.contains(key))
            m_data->clear(key);
    }
    m_dataKeys = nextKeys;

    // 快照是订阅/重连后的权威状态：新 daemon 的 rev 可能和断线前相同，
    // 仍然通知一次，否则观察者看不到重连后的第一帧。
    publish(rev, true);
}

void NosdTopicState::applyPatch(quint64 rev, const QVariantMap &fields)
{
    applySpecial(fields, false);

    for (auto it = fields.cbegin(); it != fields.cend(); ++it) {
        if (isSpecialField(it.key()))
            continue;
        updateScalar(it.key(), it.value());
        m_dataKeys.insert(it.key());
    }
    publish(rev, false);
}

void NosdTopicState::applyListDelta(quint64 rev, const QVariantList &ops)
{
    m_list->applyOps(ops);
    publish(rev, false);
}

void NosdTopicState::deliverEvent(const QString &name, const QVariant &payload)
{
    emit eventReceived(name, payload);
}
