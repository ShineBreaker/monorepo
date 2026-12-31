#include "ring_series.hpp"

#include <QMetaType>

#include <bit>

NosdRingSeries::NosdRingSeries(QObject *parent)
    : QObject(parent)
{
}

void NosdRingSeries::refresh(bool bumpRevision)
{
    const int oldCount = int(m_valuesVariant.size());
    const double oldLatest = m_latest;
    const double oldMin = m_min;
    const double oldMax = m_max;

    const int newCount = int(m_values.size());
    const double newLatest = newCount > 0 ? m_values.last() : 0.0;
    double newMin = 0.0;
    double newMax = 0.0;
    if (newCount > 0) {
        newMin = m_values.first();
        newMax = newMin;
        for (double v : m_values) {
            if (v < newMin)
                newMin = v;
            if (v > newMax)
                newMax = v;
        }
    }

    QVariantList newVariant;
    newVariant.reserve(newCount);
    for (double v : m_values)
        newVariant.append(v);

    if (newCount != oldCount)
        emit countChanged();
    if (newLatest != oldLatest) {
        m_latest = newLatest;
        emit latestChanged();
    }
    if (newMin != oldMin) {
        m_min = newMin;
        emit minChanged();
    }
    if (newMax != oldMax) {
        m_max = newMax;
        emit maxChanged();
    }
    if (newVariant != m_valuesVariant) {
        m_valuesVariant = newVariant;
        emit valuesChanged();
    }
    if (bumpRevision) {
        ++m_revision;
        emit revisionChanged();
    }
}

void NosdRingSeries::setCapacity(int capacity)
{
    capacity = qMax(1, capacity);
    if (m_capacity == capacity)
        return;
    m_capacity = capacity;
    bool trimmed = false;
    while (m_values.size() > m_capacity) {
        m_values.removeFirst();
        trimmed = true;
    }
    emit capacityChanged();
    if (trimmed)
        refresh(true);
}

void NosdRingSeries::push(double value)
{
    if (m_capacity <= 0)
        return;
    if (m_values.size() >= m_capacity)
        m_values.removeFirst();
    m_values.append(value);
    refresh(true);
}

void NosdRingSeries::setValues(const QVariantList &values)
{
    QVector<double> next;
    next.reserve(values.size());
    for (const QVariant &item : values) {
        bool ok = false;
        const double value = item.toDouble(&ok);
        if (ok)
            next.append(value);
    }
    while (next.size() > m_capacity)
        next.removeFirst();
    if (next == m_values)
        return;
    m_values = next;
    refresh(true);
}

void NosdRingSeries::clear()
{
    if (m_values.isEmpty())
        return;
    m_values.clear();
    refresh(true);
}

NosdSpectrum::NosdSpectrum(QObject *parent)
    : QObject(parent)
{
}

void NosdSpectrum::setFromVariant(const QVariant &value)
{
    if (value.typeId() == QMetaType::QByteArray) {
        setBytes(value.toByteArray());
    } else if (value.typeId() == QMetaType::QVariantList) {
        setBars(value.toList());
    } else if (value.canConvert<QVariantList>()) {
        setBars(value.toList());
    } else {
        clear();
    }
}

void NosdSpectrum::setBytes(const QByteArray &bytes)
{
    const int count = int(bytes.size() / 4);
    QVariantList bars;
    bars.reserve(count);
    const auto *p = reinterpret_cast<const uchar *>(bytes.constData());
    for (int i = 0; i < count; ++i) {
        const quint32 bits = quint32(p[i * 4]) | (quint32(p[i * 4 + 1]) << 8)
            | (quint32(p[i * 4 + 2]) << 16) | (quint32(p[i * 4 + 3]) << 24);
        bars.append(double(std::bit_cast<float>(bits)));
    }
    applyBars(bars);
}

void NosdSpectrum::setBars(const QVariantList &bars)
{
    QVariantList next;
    next.reserve(bars.size());
    for (const QVariant &item : bars) {
        bool ok = false;
        const double value = item.toDouble(&ok);
        next.append(ok ? value : 0.0);
    }
    applyBars(next);
}

void NosdSpectrum::clear()
{
    applyBars({});
}

void NosdSpectrum::applyBars(const QVariantList &bars)
{
    if (bars == m_bars)
        return;
    const int oldCount = int(m_bars.size());
    const bool wasActive = !m_bars.isEmpty();
    m_bars = bars;
    emit barsChanged();
    if (int(m_bars.size()) != oldCount)
        emit barCountChanged();
    if (!m_bars.isEmpty() != wasActive)
        emit activeChanged();
    ++m_revision;
    emit revisionChanged();
}
