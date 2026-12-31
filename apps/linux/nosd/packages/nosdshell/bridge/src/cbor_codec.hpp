#pragma once

#include <QByteArray>
#include <QString>
#include <QVariant>
#include <QVariantMap>

// nosd-protocol 的 RFC 8949 CBOR 子集：
// definite-length、最短整数编码、文本键 map、嵌套深度 <= 64、无尾随字节。
inline constexpr quint32 kNosdMaxFrameLen = 16u * 1024u * 1024u;
inline constexpr int kNosdMaxDepth = 64;

QByteArray encodeCborValue(const QVariant &value, QString *error = nullptr);
bool decodeCborValue(const QByteArray &bytes, QVariant &out, QString *error = nullptr);

// 帧格式：[uint32_le payload_len][cbor_bytes]
QByteArray encodeFrame(const QVariantMap &message, QString *error = nullptr);
bool decodeFramePayload(const QByteArray &payload, QVariant &out, QString *error = nullptr);
