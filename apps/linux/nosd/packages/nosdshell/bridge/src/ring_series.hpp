#pragma once

#include <QByteArray>
#include <QObject>
#include <QVariant>
#include <QVariantList>
#include <QVector>

class NosdRingSeries : public QObject
{
    Q_OBJECT
    Q_PROPERTY(int capacity READ capacity WRITE setCapacity NOTIFY capacityChanged)
    Q_PROPERTY(int count READ count NOTIFY countChanged)
    Q_PROPERTY(double latest READ latest NOTIFY latestChanged)
    Q_PROPERTY(double min READ min NOTIFY minChanged)
    Q_PROPERTY(double max READ max NOTIFY maxChanged)
    Q_PROPERTY(QVariantList values READ values NOTIFY valuesChanged)
    Q_PROPERTY(quint64 revision READ revision NOTIFY revisionChanged)
public:
    explicit NosdRingSeries(QObject *parent = nullptr);

    int capacity() const { return m_capacity; }
    void setCapacity(int capacity);
    int count() const { return int(m_values.size()); }
    double latest() const { return m_latest; }
    double min() const { return m_min; }
    double max() const { return m_max; }
    QVariantList values() const { return m_valuesVariant; }
    quint64 revision() const { return m_revision; }

    Q_INVOKABLE void push(double value);
    Q_INVOKABLE void setValues(const QVariantList &values);
    Q_INVOKABLE void clear();

signals:
    void capacityChanged();
    void countChanged();
    void latestChanged();
    void minChanged();
    void maxChanged();
    void valuesChanged();
    void revisionChanged();

private:
    void refresh(bool bumpRevision);

    int m_capacity = 60;
    QVector<double> m_values;
    QVariantList m_valuesVariant;
    double m_latest = 0.0;
    double m_min = 0.0;
    double m_max = 0.0;
    quint64 m_revision = 0;
};

class NosdSpectrum : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QVariantList bars READ bars NOTIFY barsChanged)
    Q_PROPERTY(int barCount READ barCount NOTIFY barCountChanged)
    Q_PROPERTY(bool active READ active NOTIFY activeChanged)
    Q_PROPERTY(quint64 revision READ revision NOTIFY revisionChanged)
public:
    explicit NosdSpectrum(QObject *parent = nullptr);

    QVariantList bars() const { return m_bars; }
    int barCount() const { return int(m_bars.size()); }
    bool active() const { return !m_bars.isEmpty(); }
    quint64 revision() const { return m_revision; }

    void setFromVariant(const QVariant &value);
    void setBytes(const QByteArray &bytes);
    void setBars(const QVariantList &bars);
    Q_INVOKABLE void clear();

signals:
    void barsChanged();
    void barCountChanged();
    void activeChanged();
    void revisionChanged();

private:
    void applyBars(const QVariantList &bars);

    QVariantList m_bars;
    quint64 m_revision = 0;
};
