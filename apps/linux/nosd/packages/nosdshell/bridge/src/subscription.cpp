#include "subscription.hpp"

#include "nosd_core.hpp"

#include <QQmlEngine>

NosdSubscription::NosdSubscription(QObject *parent)
    : QObject(parent)
{
}

NosdSubscription::~NosdSubscription()
{
    if (m_core && !m_applied.isEmpty())
        m_core->releaseTopics(m_applied);
}

void NosdSubscription::classBegin()
{
    m_completed = false;
}

void NosdSubscription::componentComplete()
{
    m_completed = true;
    resolveCore();
    apply();
}

void NosdSubscription::resolveCore()
{
    if (m_coreOverride) {
        m_core = m_coreOverride;
        return;
    }
    QJSEngine *js = qmlEngine(this);
    if (!js)
        return;
    if (auto *engine = qobject_cast<QQmlEngine *>(js)) {
        if (NosdCore *core = engine->singletonInstance<NosdCore *>("Nosd.Core", "NosdCore"))
            m_core = core;
    }
}

void NosdSubscription::setCore(NosdCore *core)
{
    if (m_coreOverride == core)
        return;
    if (m_core && !m_applied.isEmpty()) {
        m_core->releaseTopics(m_applied);
        m_applied.clear();
    }
    m_coreOverride = core;
    m_core = core;
    apply();
}

void NosdSubscription::setTopics(const QStringList &topics)
{
    if (m_topics == topics)
        return;
    m_topics = topics;
    emit topicsChanged();
    apply();
}

void NosdSubscription::setActive(bool active)
{
    if (m_active == active)
        return;
    m_active = active;
    emit activeChanged();
    apply();
}

void NosdSubscription::apply()
{
    if (!m_completed && qmlEngine(this))
        return;
    if (!m_core && !m_coreOverride)
        resolveCore();
    if (!m_core)
        return;

    QStringList target;
    if (m_active) {
        for (const QString &topic : m_topics) {
            if (!topic.isEmpty() && !target.contains(topic))
                target.append(topic);
        }
    }
    if (target == m_applied)
        return;

    QStringList added;
    QStringList removed;
    for (const QString &topic : target) {
        if (!m_applied.contains(topic))
            added.append(topic);
    }
    for (const QString &topic : m_applied) {
        if (!target.contains(topic))
            removed.append(topic);
    }
    if (!added.isEmpty())
        m_core->acquireTopics(added);
    if (!removed.isEmpty())
        m_core->releaseTopics(removed);
    m_applied = target;
}
