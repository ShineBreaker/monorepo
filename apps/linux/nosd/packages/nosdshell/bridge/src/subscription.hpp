#pragma once

#include <QObject>
#include <QPointer>
#include <QStringList>
#include <QtQml/qqmlparserstatus.h>

class NosdCore;

class NosdSubscription : public QObject, public QQmlParserStatus
{
    Q_OBJECT
    Q_INTERFACES(QQmlParserStatus)
    Q_PROPERTY(QStringList topics READ topics WRITE setTopics NOTIFY topicsChanged)
    Q_PROPERTY(bool active READ active WRITE setActive NOTIFY activeChanged)
public:
    explicit NosdSubscription(QObject *parent = nullptr);
    ~NosdSubscription() override;

    QStringList topics() const { return m_topics; }
    void setTopics(const QStringList &topics);
    bool active() const { return m_active; }
    void setActive(bool active);

    void setCore(NosdCore *core);
    void classBegin() override;
    void componentComplete() override;

signals:
    void topicsChanged();
    void activeChanged();

private:
    void resolveCore();
    void apply();

    QStringList m_topics;
    QStringList m_applied;
    QPointer<NosdCore> m_core;
    NosdCore *m_coreOverride = nullptr;
    bool m_active = true;
    bool m_completed = false;
};
