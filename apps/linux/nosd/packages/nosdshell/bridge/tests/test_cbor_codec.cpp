#include "cbor_codec.hpp"

#include <QDateTime>
#include <QJSEngine>
#include <QMetaType>
#include <QTest>

#include <limits>

namespace {

QByteArray hex(const char *text)
{
    return QByteArray::fromHex(QByteArray(text).replace(' ', ""));
}

QString hexText(const QByteArray &bytes)
{
    return QString::fromLatin1(bytes.toHex());
}

} // namespace

class TestCborCodec : public QObject
{
    Q_OBJECT
private slots:
    void encodingPrimitives();
    void decodingPrimitives();
    void rejectsMalformedCbor();
    void rejectsDepthOverLimit();
    void encodesQjsValues();
    void frameEncodingAndValidation();
    void protocolMessagesRoundtrip();
};

void TestCborCodec::encodingPrimitives()
{
    QString error;
    auto enc = [&](const QVariant &value) {
        error.clear();
        return encodeCborValue(value, &error);
    };

    QCOMPARE(hexText(enc(QVariant())), QStringLiteral("f6"));
    QCOMPARE(hexText(enc(QVariant::fromValue<std::nullptr_t>(nullptr))), QStringLiteral("f6"));
    QCOMPARE(hexText(enc(QVariant(false))), QStringLiteral("f4"));
    QCOMPARE(hexText(enc(QVariant(true))), QStringLiteral("f5"));

    const QList<QPair<QVariant, const char *>> unsignedCases = {
        {QVariant(0), "00"},
        {QVariant(1), "01"},
        {QVariant(23), "17"},
        {QVariant(24), "1818"},
        {QVariant(255), "18ff"},
        {QVariant(256), "190100"},
        {QVariant(65535), "19ffff"},
        {QVariant(65536), "1a00010000"},
        {QVariant(quint32(0xffffffffu)), "1affffffff"},
        {QVariant::fromValue<quint64>(0x100000000ULL), "1b0000000100000000"},
        {QVariant::fromValue<quint64>(std::numeric_limits<quint64>::max()),
         "1bffffffffffffffff"},
        {QVariant::fromValue<quint64>(1), "01"},
    };
    for (const auto &entry : unsignedCases)
        QCOMPARE(hexText(enc(entry.first)), QString::fromLatin1(entry.second));

    const QList<QPair<QVariant, const char *>> negativeCases = {
        {QVariant(-1), "20"},
        {QVariant(-10), "29"},
        {QVariant(-24), "37"},
        {QVariant(-25), "3818"},
        {QVariant(-256), "38ff"},
        {QVariant(-257), "390100"},
        {QVariant(-65536), "39ffff"},
        {QVariant(-65537), "3a00010000"},
        {QVariant::fromValue<qint64>(std::numeric_limits<qint64>::min()),
         "3b7fffffffffffffff"},
    };
    for (const auto &entry : negativeCases)
        QCOMPARE(hexText(enc(entry.first)), QString::fromLatin1(entry.second));

    QCOMPARE(hexText(enc(QVariant(1.5))), QStringLiteral("fb3ff8000000000000"));
    QCOMPARE(hexText(enc(QVariant(-0.0))), QStringLiteral("fb8000000000000000"));
    QCOMPARE(hexText(enc(QVariant(std::numeric_limits<double>::infinity()))),
             QStringLiteral("fb7ff0000000000000"));
    QCOMPARE(hexText(enc(QVariant(1.5f))), QStringLiteral("fb3ff8000000000000"));

    QCOMPARE(hexText(enc(QVariant(QByteArray()))), QStringLiteral("40"));
    QCOMPARE(hexText(enc(QVariant(QByteArray::fromHex("000102ff")))), QStringLiteral("44000102ff"));

    QCOMPARE(hexText(enc(QVariant(QStringLiteral("")))), QStringLiteral("60"));
    QCOMPARE(hexText(enc(QVariant(QStringLiteral("hello")))), QStringLiteral("6568656c6c6f"));
    QCOMPARE(hexText(enc(QVariant(QStringLiteral("中文")))), QStringLiteral("66e4b8ade69687"));

    QVariantList list;
    list << 1 << QStringLiteral("a") << true;
    QCOMPARE(hexText(enc(list)), QStringLiteral("83016161f5"));

    QVariantMap map;
    map.insert(QStringLiteral("type"), QStringLiteral("hi"));
    map.insert(QStringLiteral("proto"), 1);
    QCOMPARE(hexText(enc(map)), QStringLiteral("a26570726f746f016474797065626869"));

    QCOMPARE(hexText(enc(QVariant(QStringList{QStringLiteral("a"), QStringLiteral("b")}))),
             QStringLiteral("8261616162"));

    QVERIFY(enc(QVariant::fromValue(QDateTime::currentDateTime())).isEmpty());
    QVERIFY(!error.isEmpty());
}

void TestCborCodec::decodingPrimitives()
{
    QString error;
    QVariant out;
    auto decode = [&](const char *hexBytes, QVariant *result) {
        error.clear();
        out = QVariant();
        const bool ok = decodeCborValue(hex(hexBytes), out, &error);
        QVERIFY2(ok, qPrintable(error));
        QVERIFY2(error.isEmpty(), qPrintable(error));
        *result = out;
    };

    QVariant value;
    decode("01", &value);
    QCOMPARE(value.typeId(), int(QMetaType::LongLong));
    QCOMPARE(value.toLongLong(), qint64(1));

    decode("00", &value);
    QCOMPARE(value.toLongLong(), qint64(0));

    decode("1bffffffffffffffff", &value);
    QCOMPARE(value.typeId(), int(QMetaType::ULongLong));
    QCOMPARE(value.toULongLong(), std::numeric_limits<quint64>::max());

    decode("3818", &value);
    QCOMPARE(value.typeId(), int(QMetaType::LongLong));
    QCOMPARE(value.toLongLong(), qint64(-25));

    decode("fb3ff8000000000000", &value);
    QCOMPARE(value.typeId(), int(QMetaType::Double));
    QCOMPARE(value.toDouble(), 1.5);

    decode("f93e00", &value);
    QCOMPARE(value.toDouble(), 1.5);

    decode("fa3fc00000", &value);
    QCOMPARE(value.toDouble(), 1.5);

    decode("f4", &value);
    QCOMPARE(value.toBool(), false);
    decode("f5", &value);
    QCOMPARE(value.toBool(), true);
    decode("f6", &value);
    QVERIFY(value.isNull());

    decode("40", &value);
    QCOMPARE(value.typeId(), int(QMetaType::QByteArray));
    QCOMPARE(value.toByteArray(), QByteArray());

    decode("44000102ff", &value);
    QCOMPARE(value.toByteArray(), QByteArray::fromHex("000102ff"));

    decode("60", &value);
    QCOMPARE(value.toString(), QString());
    decode("6568656c6c6f", &value);
    QCOMPARE(value.toString(), QStringLiteral("hello"));
    decode("66e4b8ade69687", &value);
    QCOMPARE(value.toString(), QStringLiteral("中文"));

    decode("83016161f5", &value);
    const QVariantList list = value.toList();
    QCOMPARE(list.size(), 3);
    QCOMPARE(list.at(0).toLongLong(), qint64(1));
    QCOMPARE(list.at(1).toString(), QStringLiteral("a"));
    QCOMPARE(list.at(2).toBool(), true);

    decode("a26570726f746f016474797065626869", &value);
    const QVariantMap map = value.toMap();
    QCOMPARE(map.size(), 2);
    QCOMPARE(map.value(QStringLiteral("proto")).toLongLong(), qint64(1));
    QCOMPARE(map.value(QStringLiteral("type")).toString(), QStringLiteral("hi"));

    decode("80", &value);
    QVERIFY(value.toList().isEmpty());
    decode("a0", &value);
    QVERIFY(value.toMap().isEmpty());
}

void TestCborCodec::rejectsMalformedCbor()
{
    auto expectReject = [](const QByteArray &bytes, const char *what) {
        QVariant out;
        QString error;
        const bool ok = decodeCborValue(bytes, out, &error);
        QVERIFY2(!ok, what);
        QVERIFY2(!error.isEmpty(), what);
    };

    expectReject(hex("9fff"), "indefinite array");
    expectReject(hex("bfff"), "indefinite map");
    expectReject(hex("5fff"), "indefinite bytes");
    expectReject(hex("7fff"), "indefinite text");
    expectReject(hex("ff"), "break code");
    expectReject(hex("f7"), "undefined simple value");
    expectReject(hex("f81c"), "reserved simple value");
    expectReject(hex("c000"), "tag major type");
    expectReject(hex("1c"), "invalid additional info");

    expectReject(hex("1810"), "non-canonical int 16");
    expectReject(hex("190010"), "non-canonical int 16 with 2 bytes");
    expectReject(hex("3800"), "non-canonical negative -1");
    expectReject(hex("780161"), "non-canonical text length 1");
    expectReject(hex("980100"), "non-canonical array length 1");

    expectReject(hex("62fffe"), "invalid utf-8");
    expectReject(hex("62c080"), "overlong utf-8");
    expectReject(hex("63eda080"), "utf-8 surrogate");

    expectReject(hex("0000"), "trailing bytes after null");
    expectReject(hex("656869"), "truncated text");
    expectReject(hex("8201"), "truncated array");
    expectReject(hex("a10102"), "non-text map key");
    expectReject(QByteArray(), "empty input");
}

void TestCborCodec::rejectsDepthOverLimit()
{
    QString error;
    QVariant value;

    QByteArray okBytes(64, char(0x81));
    okBytes.append(char(0x00));
    QVERIFY2(decodeCborValue(okBytes, value, &error), qPrintable(error));

    QByteArray deepBytes(65, char(0x81));
    deepBytes.append(char(0x00));
    error.clear();
    QVERIFY(!decodeCborValue(deepBytes, value, &error));
    QVERIFY(error.contains(QStringLiteral("nesting too deep")));

    QVariant nested = QVariant::fromValue<qlonglong>(0);
    for (int i = 0; i < 66; ++i)
        nested = QVariantList{nested};
    error.clear();
    QVERIFY(encodeCborValue(nested, &error).isEmpty());
    QVERIFY(error.contains(QStringLiteral("nesting too deep")));
}

void TestCborCodec::encodesQjsValues()
{
    QJSEngine engine;
    QString error;
    QVariant decoded;

    const QByteArray nullBytes = encodeCborValue(QVariant::fromValue(engine.evaluate("null")), &error);
    QVERIFY2(error.isEmpty(), qPrintable(error));
    QCOMPARE(hexText(nullBytes), QStringLiteral("f6"));

    const QByteArray numberBytes = encodeCborValue(QVariant::fromValue(engine.evaluate("2")), &error);
    QVERIFY2(error.isEmpty(), qPrintable(error));
    QCOMPARE(hexText(numberBytes), QStringLiteral("02"));

    const QJSValue object = engine.evaluate(
        "({ n: 3, f: 1.5, s: 'x', b: true, nil: null, arr: [1, 2], inner: { k: 'v' } })");
    QVERIFY2(!object.isError(), qPrintable(object.toString()));
    const QByteArray bytes = encodeCborValue(QVariant::fromValue(object), &error);
    QVERIFY2(error.isEmpty(), qPrintable(error));
    QVERIFY2(decodeCborValue(bytes, decoded, &error), qPrintable(error));

    const QVariantMap map = decoded.toMap();
    QCOMPARE(map.value(QStringLiteral("n")).typeId(), int(QMetaType::LongLong));
    QCOMPARE(map.value(QStringLiteral("n")).toLongLong(), qint64(3));
    QCOMPARE(map.value(QStringLiteral("f")).toDouble(), 1.5);
    QCOMPARE(map.value(QStringLiteral("s")).toString(), QStringLiteral("x"));
    QCOMPARE(map.value(QStringLiteral("b")).toBool(), true);
    QVERIFY(map.value(QStringLiteral("nil")).isNull());
    const QVariantList arr = map.value(QStringLiteral("arr")).toList();
    QCOMPARE(arr.size(), 2);
    QCOMPARE(arr.at(0).toLongLong(), qint64(1));
    QCOMPARE(arr.at(1).toLongLong(), qint64(2));
    QCOMPARE(map.value(QStringLiteral("inner")).toMap().value(QStringLiteral("k")).toString(),
             QStringLiteral("v"));
}

void TestCborCodec::frameEncodingAndValidation()
{
    QVariantMap hello;
    hello.insert(QStringLiteral("type"), QStringLiteral("hello"));
    hello.insert(QStringLiteral("proto"), QVariant::fromValue<quint64>(1));
    hello.insert(QStringLiteral("client"), QStringLiteral("shell"));
    hello.insert(QStringLiteral("pid"), QVariant::fromValue<quint64>(4242));

    QString error;
    const QByteArray frame = encodeFrame(hello, &error);
    QVERIFY2(error.isEmpty(), qPrintable(error));
    QVERIFY(frame.size() > 4);
    const auto *h = reinterpret_cast<const uchar *>(frame.constData());
    const quint32 len = quint32(h[0]) | (quint32(h[1]) << 8) | (quint32(h[2]) << 16)
        | (quint32(h[3]) << 24);
    QCOMPARE(len, quint32(frame.size() - 4));

    QVariant decoded;
    QVERIFY2(decodeFramePayload(frame.mid(4), decoded, &error), qPrintable(error));
    const QVariantMap map = decoded.toMap();
    QCOMPARE(map.value(QStringLiteral("type")).toString(), QStringLiteral("hello"));
    QCOMPARE(map.value(QStringLiteral("proto")).toULongLong(), quint64(1));
    QCOMPARE(map.value(QStringLiteral("pid")).toULongLong(), quint64(4242));
    QCOMPARE(map.value(QStringLiteral("client")).toString(), QStringLiteral("shell"));

    // proto / pid 必须以 CBOR unsigned integer（major 0）编码，不能是浮点或负数。
    const QByteArray payload = frame.mid(4);
    const int protoPos = payload.indexOf(QByteArray("\x65proto", 6));
    QVERIFY(protoPos >= 0);
    QCOMPARE(uchar(payload.at(protoPos + 6)), uchar(0x01));
    const int pidPos = payload.indexOf(QByteArray("\x63pid", 4));
    QVERIFY(pidPos >= 0);
    QCOMPARE(uchar(payload.at(pidPos + 4)) >> 5, uchar(0));

    error.clear();
    QVERIFY(!decodeFramePayload(QByteArray(), decoded, &error));
    QVERIFY(!error.isEmpty());
    QVERIFY(error.contains(QStringLiteral("zero")));

    error.clear();
    QVERIFY(!decodeFramePayload(QByteArray(kNosdMaxFrameLen + 1, '\0'), decoded, &error));
    QVERIFY(!error.isEmpty());

    QVariantMap huge;
    huge.insert(QStringLiteral("type"), QStringLiteral("huge"));
    huge.insert(QStringLiteral("blob"), QByteArray(kNosdMaxFrameLen, 'a'));
    error.clear();
    QVERIFY(encodeFrame(huge, &error).isEmpty());
    QVERIFY(!error.isEmpty());
}

void TestCborCodec::protocolMessagesRoundtrip()
{
    QString roundtripError;
    auto roundtrip = [&roundtripError](const QVariantMap &message) -> QVariantMap {
        QString error;
        const QByteArray frame = encodeFrame(message, &error);
        if (error.isEmpty() && !frame.isEmpty()) {
            QVariant decoded;
            if (decodeFramePayload(frame.mid(4), decoded, &error))
                return decoded.toMap();
        }
        roundtripError = error.isEmpty() ? QStringLiteral("roundtrip failed") : error;
        return {};
    };

    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("hello")},
                        {QStringLiteral("proto"), QVariant::fromValue<quint64>(1)},
                        {QStringLiteral("client"), QStringLiteral("shell")},
                        {QStringLiteral("pid"), QVariant::fromValue<quint64>(777)}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("proto").toULongLong(), quint64(1));
        QCOMPARE(got.value("pid").toULongLong(), quint64(777));
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("sub")},
                        {QStringLiteral("topics"),
                         QStringList{QStringLiteral("a"), QStringLiteral("b")}}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("topics").toStringList(),
                 (QStringList{QStringLiteral("a"), QStringLiteral("b")}));
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("unsub")},
                        {QStringLiteral("topics"), QStringList{QStringLiteral("a")}}};
        QCOMPARE(roundtrip(msg).value("topics").toStringList(),
                 QStringList{QStringLiteral("a")});
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("call")},
                        {QStringLiteral("id"), QVariant::fromValue<quint64>(9)},
                        {QStringLiteral("method"), QStringLiteral("core.ping")},
                        {QStringLiteral("args"), QVariantMap{{QStringLiteral("x"), 1}}}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("id").toULongLong(), quint64(9));
        QCOMPARE(got.value("method").toString(), QStringLiteral("core.ping"));
        QCOMPARE(got.value("args").toMap().value("x").toLongLong(), qint64(1));
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("welcome")},
                        {QStringLiteral("proto"), QVariant::fromValue<quint64>(1)},
                        {QStringLiteral("version"), QStringLiteral("1.2.3")},
                        {QStringLiteral("capabilities"),
                         QVariantList{QStringLiteral("audio"), QStringLiteral("system")}}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("version").toString(), QStringLiteral("1.2.3"));
        QCOMPARE(got.value("capabilities").toList().size(), 2);
    }
    {
        const QByteArray packed = QByteArray::fromHex("0000803f0000004000004040");
        QVariantMap state{{QStringLiteral("ssid"), QStringLiteral("home")},
                          {QStringLiteral("online"), true},
                          {QStringLiteral("rows"),
                           QVariantList{QVariantMap{{QStringLiteral("key"), QStringLiteral("a")},
                                                    {QStringLiteral("name"), QStringLiteral("A")}}}},
                          {QStringLiteral("samples"), QVariantList{1.5, -2.0}},
                          {QStringLiteral("bars"), packed}};
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("snapshot")},
                        {QStringLiteral("topic"), QStringLiteral("net.wifi")},
                        {QStringLiteral("rev"), QVariant::fromValue<quint64>(3)},
                        {QStringLiteral("state"), state}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("rev").toULongLong(), quint64(3));
        const QVariantMap gotState = got.value("state").toMap();
        QCOMPARE(gotState.value("ssid").toString(), QStringLiteral("home"));
        QCOMPARE(gotState.value("bars").typeId(), int(QMetaType::QByteArray));
        QCOMPARE(gotState.value("bars").toByteArray(), packed);
        QCOMPARE(gotState.value("rows").toList().size(), 1);
        QCOMPARE(gotState.value("samples").toList().at(1).toDouble(), -2.0);
    }
    {
        const QVariantList ops{
            QVariantMap{{QStringLiteral("op"), QStringLiteral("reset")},
                        {QStringLiteral("rows"), QVariantList{}}},
            QVariantMap{{QStringLiteral("op"), QStringLiteral("upsert")},
                        {QStringLiteral("key"), QStringLiteral("a")},
                        {QStringLiteral("index"), QVariant::fromValue<quint64>(2)},
                        {QStringLiteral("row"),
                         QVariantMap{{QStringLiteral("key"), QStringLiteral("a")},
                                     {QStringLiteral("v"), 1}}}},
            QVariantMap{{QStringLiteral("op"), QStringLiteral("upsert")},
                        {QStringLiteral("key"), QStringLiteral("b")},
                        {QStringLiteral("row"),
                         QVariantMap{{QStringLiteral("key"), QStringLiteral("b")}}}},
            QVariantMap{{QStringLiteral("op"), QStringLiteral("remove")},
                        {QStringLiteral("key"), QStringLiteral("b")}},
            QVariantMap{{QStringLiteral("op"), QStringLiteral("move")},
                        {QStringLiteral("key"), QStringLiteral("a")},
                        {QStringLiteral("index"), QVariant::fromValue<quint64>(0)}},
            QVariantMap{{QStringLiteral("op"), QStringLiteral("patch")},
                        {QStringLiteral("key"), QStringLiteral("a")},
                        {QStringLiteral("fields"),
                         QVariantMap{{QStringLiteral("v"), 2}}}},
        };
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("list_delta")},
                        {QStringLiteral("topic"), QStringLiteral("list")},
                        {QStringLiteral("rev"), QVariant::fromValue<quint64>(4)},
                        {QStringLiteral("ops"), ops}};
        const QVariantMap got = roundtrip(msg);
        const QVariantList gotOps = got.value("ops").toList();
        QCOMPARE(gotOps.size(), 6);
        QCOMPARE(gotOps.at(1).toMap().value("index").toULongLong(), quint64(2));
        QCOMPARE(gotOps.at(5).toMap().value("fields").toMap().value("v").toLongLong(), qint64(2));
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("patch")},
                        {QStringLiteral("topic"), QStringLiteral("net.wifi")},
                        {QStringLiteral("rev"), QVariant::fromValue<quint64>(5)},
                        {QStringLiteral("fields"), QVariantMap{{QStringLiteral("online"), false}}}};
        QCOMPARE(roundtrip(msg).value("fields").toMap().value("online").toBool(), false);
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("reply")},
                        {QStringLiteral("id"), QVariant::fromValue<quint64>(11)},
                        {QStringLiteral("ok"), true},
                        {QStringLiteral("result"),
                         QVariantMap{{QStringLiteral("pong"), true}}}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("id").toULongLong(), quint64(11));
        QCOMPARE(got.value("ok").toBool(), true);
        QCOMPARE(got.value("result").toMap().value("pong").toBool(), true);
        QVERIFY(!got.contains("error"));
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("reply")},
                        {QStringLiteral("id"), QVariant::fromValue<quint64>(12)},
                        {QStringLiteral("ok"), false},
                        {QStringLiteral("error"), QStringLiteral("boom")}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("ok").toBool(), false);
        QCOMPARE(got.value("error").toString(), QStringLiteral("boom"));
        QVERIFY(!got.contains("result"));
    }
    {
        QVariantMap msg{{QStringLiteral("type"), QStringLiteral("event")},
                        {QStringLiteral("topic"), QStringLiteral("event.feed")},
                        {QStringLiteral("name"), QStringLiteral("alert")},
                        {QStringLiteral("payload"),
                         QVariantMap{{QStringLiteral("msg"), QStringLiteral("hi")}}}};
        const QVariantMap got = roundtrip(msg);
        QCOMPARE(got.value("topic").toString(), QStringLiteral("event.feed"));
        QCOMPARE(got.value("name").toString(), QStringLiteral("alert"));
        QCOMPARE(got.value("payload").toMap().value("msg").toString(), QStringLiteral("hi"));
    }
    QVERIFY2(roundtripError.isEmpty(), qPrintable(roundtripError));
}

QTEST_MAIN(TestCborCodec)
#include "test_cbor_codec.moc"
