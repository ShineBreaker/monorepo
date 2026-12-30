#pragma once

#include "list_model.hpp"
#include "ring_series.hpp"

#include <QObject>
#include <QQmlPropertyMap>
#include <QSet>
#include <QString>
#include <QVariant>
#include <QVariantList>
#include <QVariantMap>

class NosdTopicState : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QString topic READ topic CONSTANT)
    Q_PROPERTY(quint64 rev READ rev NOTIFY revChanged)
    Q_PROPERTY(bool ready READ ready NOTIFY readyChanged)
    Q_PROPERTY(QQmlPropertyMap *data READ data CONSTANT)
    Q_PROPERTY(NosdListModel *list READ list CONSTANT)
    Q_PROPERTY(NosdRingSeries *series READ series CONSTANT)
    Q_PROPERTY(NosdSpectrum *spectrum READ spectrum CONSTANT)
public:
    explicit NosdTopicState(const QString &topic, QObject *parent = nullptr);

    QString topic() const { return m_topic; }
    quint64 rev() const { return m_rev; }
    bool ready() const { return m_ready; }
    QQmlPropertyMap *data() const { return m_data; }
    NosdListModel *list() const { return m_list; }
    NosdRingSeries *series() const { return m_series; }
    NosdSpectrum *spectrum() const { return m_spectrum; }

    void applySnapshot(quint64 rev, const QVariantMap &state);
    void applyPatch(quint64 rev, const QVariantMap &fields);
    void applyListDelta(quint64 rev, const QVariantList &ops);
    void deliverEvent(const QString &name, const QVariant &payload);

signals:
    void revChanged();
    void readyChanged();
    void eventReceived(const QString &name, const QVariant &payload);

private:
    void setRev(quint64 rev);
    void markReady();
    void updateScalar(const QString &key, const QVariant &value);
    void applySpecial(const QVariantMap &fields, bool snapshot);

    QString m_topic;
    quint64 m_rev = 0;
    bool m_ready = false;
    QQmlPropertyMap *m_data = nullptr;
    NosdListModel *m_list = nullptr;
    NosdRingSeries *m_series = nullptr;
    NosdSpectrum *m_spectrum = nullptr;
    QSet<QString> m_dataKeys;
};
