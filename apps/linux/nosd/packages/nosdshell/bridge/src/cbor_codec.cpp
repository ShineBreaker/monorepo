#include "cbor_codec.hpp"

#include <QJSValue>
#include <QMetaType>
#include <QStringList>

#include <cmath>
#include <cstddef>
#include <cstring>
#include <limits>

namespace {

void setError(QString *error, const QString &message)
{
    if (error)
        *error = message;
}

void encodeHead(QByteArray &out, quint8 major, quint64 value)
{
    const quint8 mt = quint8(major << 5);
    if (value <= 23) {
        out.append(char(mt | value));
    } else if (value <= 0xff) {
        out.append(char(mt | 24));
        out.append(char(value));
    } else if (value <= 0xffff) {
        out.append(char(mt | 25));
        out.append(char(value >> 8));
        out.append(char(value));
    } else if (value <= 0xffffffffULL) {
        out.append(char(mt | 26));
        for (int i = 3; i >= 0; --i)
            out.append(char(quint32(value) >> (8 * i)));
    } else {
        out.append(char(mt | 27));
        for (int i = 7; i >= 0; --i)
            out.append(char(value >> (8 * i)));
    }
}

void encodeSigned(QByteArray &out, qint64 value)
{
    if (value >= 0)
        encodeHead(out, 0, quint64(value));
    else
        encodeHead(out, 1, quint64(-(value + 1)));
}

bool encodeVariant(const QVariant &value, QByteArray &out, int depth, QString *error)
{
    if (depth > kNosdMaxDepth) {
        setError(error, QStringLiteral("nesting too deep"));
        return false;
    }
    if (!value.isValid() || value.metaType() == QMetaType::fromType<std::nullptr_t>()) {
        out.append(char(0xf6));
        return true;
    }

    switch (value.typeId()) {
    case QMetaType::Bool:
        out.append(char(value.toBool() ? 0xf5 : 0xf4));
        return true;
    case QMetaType::Int:
    case QMetaType::LongLong:
    case QMetaType::Short:
    case QMetaType::Long:
        encodeSigned(out, value.toLongLong());
        return true;
    case QMetaType::UInt:
    case QMetaType::ULongLong:
    case QMetaType::UShort:
    case QMetaType::ULong:
        encodeHead(out, 0, value.toULongLong());
        return true;
    case QMetaType::Float:
    case QMetaType::Double: {
        const double d = value.toDouble();
        quint64 bits = 0;
        std::memcpy(&bits, &d, sizeof bits);
        out.append(char(0xfb));
        for (int i = 7; i >= 0; --i)
            out.append(char(bits >> (8 * i)));
        return true;
    }
    case QMetaType::QString: {
        const QByteArray utf8 = value.toString().toUtf8();
        encodeHead(out, 3, quint64(utf8.size()));
        out.append(utf8);
        return true;
    }
    case QMetaType::QByteArray: {
        const QByteArray bytes = value.toByteArray();
        encodeHead(out, 2, quint64(bytes.size()));
        out.append(bytes);
        return true;
    }
    case QMetaType::QStringList: {
        const QStringList list = value.toStringList();
        encodeHead(out, 4, quint64(list.size()));
        for (const QString &item : list) {
            const QByteArray utf8 = item.toUtf8();
            encodeHead(out, 3, quint64(utf8.size()));
            out.append(utf8);
        }
        return true;
    }
    case QMetaType::QVariantList: {
        const QVariantList list = value.toList();
        encodeHead(out, 4, quint64(list.size()));
        for (const QVariant &item : list) {
            if (!encodeVariant(item, out, depth + 1, error))
                return false;
        }
        return true;
    }
    case QMetaType::QVariantMap: {
        const QVariantMap map = value.toMap();
        encodeHead(out, 5, quint64(map.size()));
        for (auto it = map.cbegin(); it != map.cend(); ++it) {
            const QByteArray key = it.key().toUtf8();
            encodeHead(out, 3, quint64(key.size()));
            out.append(key);
            if (!encodeVariant(it.value(), out, depth + 1, error))
                return false;
        }
        return true;
    }
    default:
        break;
    }

    if (value.typeId() == qMetaTypeId<QJSValue>()) {
        const QJSValue js = value.value<QJSValue>();
        if (js.isNull() || js.isUndefined()) {
            out.append(char(0xf6));
            return true;
        }
        if (js.isBool()) {
            out.append(char(js.toBool() ? 0xf5 : 0xf4));
            return true;
        }
        if (js.isString())
            return encodeVariant(QVariant(js.toString()), out, depth, error);
        if (js.isNumber()) {
            const double d = js.toNumber();
            if (std::isfinite(d) && std::trunc(d) == d && d >= -9007199254740992.0
                && d <= 9007199254740992.0) {
                encodeSigned(out, qint64(d));
                return true;
            }
            return encodeVariant(QVariant(d), out, depth, error);
        }
        return encodeVariant(js.toVariant(), out, depth, error);
    }

    setError(error,
             QStringLiteral("unsupported CBOR encode type: %1")
                 .arg(QString::fromLatin1(value.metaType().name())));
    return false;
}

bool isValidUtf8(const char *data, qsizetype size)
{
    const auto *bytes = reinterpret_cast<const uchar *>(data);
    qsizetype i = 0;
    while (i < size) {
        const uchar c = bytes[i];
        if (c < 0x80) {
            ++i;
            continue;
        }
        int len = 0;
        quint32 cp = 0;
        if ((c & 0xe0) == 0xc0) {
            len = 2;
            cp = c & 0x1fu;
        } else if ((c & 0xf0) == 0xe0) {
            len = 3;
            cp = c & 0x0fu;
        } else if ((c & 0xf8) == 0xf0) {
            len = 4;
            cp = c & 0x07u;
        } else {
            return false;
        }
        if (i + len > size)
            return false;
        for (int k = 1; k < len; ++k) {
            const uchar cc = bytes[i + k];
            if ((cc & 0xc0) != 0x80)
                return false;
            cp = (cp << 6) | (cc & 0x3fu);
        }
        if ((len == 2 && cp < 0x80) || (len == 3 && cp < 0x800)
            || (len == 4 && (cp < 0x10000 || cp > 0x10ffff)))
            return false;
        if (cp >= 0xd800 && cp <= 0xdfff)
            return false;
        i += len;
    }
    return true;
}

double halfToDouble(quint16 bits)
{
    const quint32 sign = (bits >> 15) & 1u;
    const quint32 exp = (bits >> 10) & 0x1fu;
    const quint32 frac = bits & 0x3ffu;
    quint32 f32 = 0;
    if (exp == 0) {
        if (frac == 0) {
            f32 = sign << 31;
        } else {
            int e = 127 - 15 + 1;
            quint32 f = frac;
            while ((f & 0x400u) == 0) {
                f <<= 1;
                --e;
            }
            f &= 0x3ffu;
            f32 = (sign << 31) | (quint32(e) << 23) | (f << 13);
        }
    } else if (exp == 0x1f) {
        const quint32 mantissa = frac == 0 ? 0u : ((frac << 13) | 0x40000000u);
        f32 = (sign << 31) | (0xffu << 23) | mantissa;
    } else {
        f32 = (sign << 31) | ((exp + 127 - 15) << 23) | (frac << 13);
    }
    float f = 0.0f;
    std::memcpy(&f, &f32, sizeof f);
    return double(f);
}

struct Reader {
    const QByteArray &data;
    qsizetype pos = 0;
    QString *error = nullptr;
};

struct Head {
    quint8 major = 0;
    quint8 ai = 0;
    quint64 arg = 0;
};

bool fail(Reader &r, const QString &message)
{
    setError(r.error, message);
    return false;
}

bool readHead(Reader &r, Head &head)
{
    if (r.pos >= r.data.size())
        return fail(r, QStringLiteral("unexpected end of CBOR input"));
    const quint8 initial = quint8(r.data.at(r.pos++));
    head.major = initial >> 5;
    head.ai = initial & 0x1f;
    if (head.ai == 31)
        return fail(r, QStringLiteral("indefinite length is not supported"));
    if (head.ai <= 23) {
        head.arg = head.ai;
        return true;
    }
    int width = 0;
    switch (head.ai) {
    case 24:
        width = 1;
        break;
    case 25:
        width = 2;
        break;
    case 26:
        width = 4;
        break;
    case 27:
        width = 8;
        break;
    default:
        return fail(r, QStringLiteral("invalid additional info"));
    }
    if (r.pos + width > r.data.size())
        return fail(r, QStringLiteral("unexpected end of CBOR input"));
    quint64 arg = 0;
    for (int i = 0; i < width; ++i)
        arg = (arg << 8) | quint8(r.data.at(r.pos++));
    head.arg = arg;
    if (head.major <= 5) {
        const int canonical = arg <= 23 ? 0
            : arg <= 0xff                 ? 1
            : arg <= 0xffff               ? 2
            : arg <= 0xffffffffULL        ? 4
                                          : 8;
        if (width != canonical)
            return fail(r, QStringLiteral("non-canonical integer encoding"));
    }
    return true;
}

bool readLength(Reader &r, quint64 arg, qsizetype &len)
{
    if (arg > kNosdMaxFrameLen)
        return fail(r, QStringLiteral("declared length exceeds input limit"));
    if (arg > quint64(r.data.size() - r.pos))
        return fail(r, QStringLiteral("unexpected end of CBOR input"));
    len = qsizetype(arg);
    return true;
}

bool readValue(Reader &r, int depth, QVariant &out)
{
    if (depth > kNosdMaxDepth)
        return fail(r, QStringLiteral("nesting too deep"));
    Head head;
    if (!readHead(r, head))
        return false;

    switch (head.major) {
    case 0:
        if (head.arg <= quint64(std::numeric_limits<qint64>::max()))
            out = QVariant::fromValue<qint64>(qint64(head.arg));
        else
            out = QVariant::fromValue<quint64>(head.arg);
        return true;
    case 1:
        if (head.arg <= quint64(std::numeric_limits<qint64>::max()))
            out = QVariant::fromValue<qint64>(qint64(-1 - qint64(head.arg)));
        else
            out = QVariant::fromValue<double>(-1.0 - double(head.arg));
        return true;
    case 2: {
        qsizetype len = 0;
        if (!readLength(r, head.arg, len))
            return false;
        out = QByteArray(r.data.constData() + r.pos, len);
        r.pos += len;
        return true;
    }
    case 3: {
        qsizetype len = 0;
        if (!readLength(r, head.arg, len))
            return false;
        if (!isValidUtf8(r.data.constData() + r.pos, len))
            return fail(r, QStringLiteral("invalid utf-8 text"));
        out = QString::fromUtf8(r.data.constData() + r.pos, len);
        r.pos += len;
        return true;
    }
    case 4: {
        qsizetype len = 0;
        if (!readLength(r, head.arg, len))
            return false;
        if (head.arg > 256 * 1024)
            return fail(r, QStringLiteral("array has too many items"));
        QVariantList list;
        list.reserve(len);
        for (qsizetype i = 0; i < len; ++i) {
            QVariant item;
            if (!readValue(r, depth + 1, item))
                return false;
            list.append(item);
        }
        out = list;
        return true;
    }
    case 5: {
        qsizetype len = 0;
        if (!readLength(r, head.arg, len))
            return false;
        if (head.arg > 256 * 1024)
            return fail(r, QStringLiteral("map has too many entries"));
        QVariantMap map;
        for (qsizetype i = 0; i < len; ++i) {
            QVariant key;
            if (!readValue(r, depth + 1, key))
                return false;
            if (key.typeId() != QMetaType::QString)
                return fail(r, QStringLiteral("CBOR map key must be text"));
            QVariant value;
            if (!readValue(r, depth + 1, value))
                return false;
            map.insert(key.toString(), value);
        }
        out = map;
        return true;
    }
    case 7:
        switch (head.ai) {
        case 20:
            out = QVariant::fromValue<bool>(false);
            return true;
        case 21:
            out = QVariant::fromValue<bool>(true);
            return true;
        case 22:
            out = QVariant();
            return true;
        case 25:
            out = QVariant::fromValue<double>(halfToDouble(quint16(head.arg)));
            return true;
        case 26: {
            const quint32 bits = quint32(head.arg);
            float f = 0.0f;
            std::memcpy(&f, &bits, sizeof f);
            out = QVariant::fromValue<double>(double(f));
            return true;
        }
        case 27: {
            double d = 0.0;
            const quint64 bits = head.arg;
            std::memcpy(&d, &bits, sizeof d);
            out = QVariant::fromValue<double>(d);
            return true;
        }
        default:
            return fail(r, QStringLiteral("unsupported simple or float value"));
        }
    default:
        return fail(r, QStringLiteral("unsupported major type"));
    }
}

} // namespace

QByteArray encodeCborValue(const QVariant &value, QString *error)
{
    QByteArray out;
    out.reserve(64);
    if (!encodeVariant(value, out, 0, error))
        return {};
    return out;
}

bool decodeCborValue(const QByteArray &bytes, QVariant &out, QString *error)
{
    if (bytes.size() > qsizetype(kNosdMaxFrameLen)) {
        setError(error, QStringLiteral("CBOR input exceeds 16 MiB"));
        return false;
    }
    Reader reader{bytes, 0, error};
    if (!readValue(reader, 0, out))
        return false;
    if (reader.pos != bytes.size())
        return fail(reader, QStringLiteral("trailing bytes after CBOR value"));
    return true;
}

QByteArray encodeFrame(const QVariantMap &message, QString *error)
{
    const QByteArray payload = encodeCborValue(QVariant::fromValue(message), error);
    if (payload.isEmpty()) {
        if (error && error->isEmpty())
            *error = QStringLiteral("encoded payload is empty");
        return {};
    }
    if (payload.size() > qsizetype(kNosdMaxFrameLen)) {
        setError(error, QStringLiteral("frame too large"));
        return {};
    }
    QByteArray frame;
    frame.resize(4 + payload.size());
    const quint32 len = quint32(payload.size());
    for (int i = 0; i < 4; ++i)
        frame[i] = char((len >> (8 * i)) & 0xff);
    std::memcpy(frame.data() + 4, payload.constData(), size_t(payload.size()));
    return frame;
}

bool decodeFramePayload(const QByteArray &payload, QVariant &out, QString *error)
{
    if (payload.isEmpty()) {
        setError(error, QStringLiteral("frame payload length is zero"));
        return false;
    }
    if (payload.size() > qsizetype(kNosdMaxFrameLen)) {
        setError(error, QStringLiteral("frame too large"));
        return false;
    }
    return decodeCborValue(payload, out, error);
}
