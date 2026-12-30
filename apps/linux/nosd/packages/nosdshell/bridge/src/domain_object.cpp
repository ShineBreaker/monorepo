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

void NosdTopicState::setRev(quint64 rev)
{
    if (m_rev == rev)
        return;
    m_rev = rev;
    emit revChanged();
}

void NosdTopicState::markReady()
{
    if (m_ready)
        return;
    m_ready = true;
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
    setRev(rev);
    markReady();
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
}

void NosdTopicState::applyPatch(quint64 rev, const QVariantMap &fields)
{
    setRev(rev);
    markReady();
    applySpecial(fields, false);

    for (auto it = fields.cbegin(); it != fields.cend(); ++it) {
        if (isSpecialField(it.key()))
            continue;
        updateScalar(it.key(), it.value());
        m_dataKeys.insert(it.key());
    }
}

void NosdTopicState::applyListDelta(quint64 rev, const QVariantList &ops)
{
    setRev(rev);
    markReady();
    m_list->applyOps(ops);
}

void NosdTopicState::deliverEvent(const QString &name, const QVariant &payload)
{
    emit eventReceived(name, payload);
}
