use nosd_protocol::{decode_cbor, encode_cbor, DecodeLimits, ProtocolError, Value};

fn roundtrip_value(value: &Value) {
    let bytes = encode_cbor(value);
    let decoded = decode_cbor(&bytes).expect("decode");
    assert_eq!(&decoded, value);
}

#[test]
fn cbor_roundtrip_primitives() {
    let values = vec![
        Value::Null,
        Value::Bool(false),
        Value::Bool(true),
        Value::Unsigned(0),
        Value::Unsigned(1),
        Value::Unsigned(23),
        Value::Unsigned(24),
        Value::Unsigned(255),
        Value::Unsigned(256),
        Value::Unsigned(65535),
        Value::Unsigned(65536),
        Value::Unsigned(u64::from(u32::MAX)),
        Value::Unsigned(u64::from(u32::MAX) + 1),
        Value::Unsigned(u64::MAX),
        Value::Negative(0),  // -1
        Value::Negative(9),  // -10
        Value::Negative(23), // -24
        Value::Negative(24), // -25
        Value::Negative(255),
        Value::Negative(256),
        Value::Negative(65535),
        Value::Negative(u64::from(u32::MAX)),
        Value::Negative(u64::MAX), // i64::MIN
        Value::Float(0.0),
        Value::Float(-0.0),
        Value::Float(1.5),
        Value::Float(-12345.625),
        Value::Float(f64::INFINITY),
        Value::Float(f64::NEG_INFINITY),
        Value::Bytes(vec![]),
        Value::Bytes(vec![0, 1, 2, 255]),
        Value::Text(String::new()),
        Value::Text("hello".to_owned()),
        Value::Text("中文/日本語/emoji🙂".to_owned()),
    ];
    for value in values {
        roundtrip_value(&value);
    }
}

#[test]
fn cbor_roundtrip_nested_structures() {
    let value = Value::Array(vec![
        Value::object([
            ("type", Value::from("hello")),
            ("proto", Value::Unsigned(1)),
            ("client", Value::from("shell")),
            ("pid", Value::Unsigned(42)),
        ]),
        Value::Map(vec![
            (Value::Unsigned(1), Value::from("int-key")),
            (Value::Bytes(vec![0xaa]), Value::Bool(true)),
        ]),
        Value::Array(vec![]),
        Value::Map(vec![]),
    ]);
    roundtrip_value(&value);
}

#[test]
fn cbor_nan_roundtrip_preserves_payload() {
    let value = Value::Float(f64::from_bits(0x7ff8_0000_0000_0001));
    let bytes = encode_cbor(&value);
    let decoded = decode_cbor(&bytes).expect("decode");
    match decoded {
        Value::Float(f) => assert_eq!(f.to_bits(), 0x7ff8_0000_0000_0001),
        other => panic!("expected float, got {other:?}"),
    }
}

#[test]
fn cbor_rejects_truncated_input() {
    let value = Value::object([("k", Value::from("value")), ("n", Value::Unsigned(12345))]);
    let bytes = encode_cbor(&value);
    for cut in 0..bytes.len() - 1 {
        let err = decode_cbor(&bytes[..cut]).unwrap_err();
        match err {
            ProtocolError::UnexpectedEof | ProtocolError::InvalidCbor(_) => {}
            other => panic!("unexpected error at cut {cut}: {other:?}"),
        }
    }
}

#[test]
fn cbor_rejects_trailing_bytes() {
    let mut bytes = encode_cbor(&Value::Null);
    bytes.push(0x00);
    let err = decode_cbor(&bytes).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("trailing bytes after CBOR value")
    ));
}

#[test]
fn cbor_rejects_invalid_utf8_text() {
    // major type 3 (text), length 2, bytes 0xff 0xfe
    let bytes = vec![0x62, 0xff, 0xfe];
    let err = decode_cbor(&bytes).unwrap_err();
    assert!(matches!(err, ProtocolError::InvalidUtf8));
}

#[test]
fn cbor_rejects_non_canonical_integer_encoding() {
    // 0x18 0x10 表示 16，但 canonical 应为 0x10
    let err = decode_cbor(&[0x18, 0x10]).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("non-canonical integer encoding")
    ));

    // 0x19 0x00 0x10 也非 canonical
    let err = decode_cbor(&[0x19, 0x00, 0x10]).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("non-canonical integer encoding")
    ));

    // 长度也要求 canonical：text 长度 1 用 0x18 0x01 非 canonical
    let err = decode_cbor(&[0x78, 0x01, b'a']).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("non-canonical integer encoding")
    ));
}

#[test]
fn cbor_rejects_indefinite_length_array() {
    // 0x9f = array indefinite length
    let err = decode_cbor(&[0x9f, 0xff]).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("indefinite length is not supported")
    ));
}

#[test]
fn cbor_rejects_indefinite_length_map() {
    let err = decode_cbor(&[0xbf, 0xff]).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("indefinite length is not supported")
    ));
}

#[test]
fn cbor_rejects_indefinite_length_bytes() {
    let err = decode_cbor(&[0x5f, 0xff]).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("indefinite length is not supported")
    ));
}

#[test]
fn cbor_rejects_unsupported_major_type() {
    // major type 6 (tag) 不在子集内
    let err = decode_cbor(&[0xc0, 0x00]).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("unsupported major type")
    ));
}

#[test]
fn cbor_rejects_nested_depth_over_limit() {
    // 70 层 array(1) 嵌套，超过默认 max_depth=64。
    let mut bytes = vec![0x81u8; 70];
    bytes.push(0x00); // unsigned 0
    let err = decode_cbor(&bytes).unwrap_err();
    assert!(matches!(err, ProtocolError::NestingTooDeep { .. }));
}

#[test]
fn cbor_rejects_too_many_items() {
    // array of 5 items, but limit max_items=4
    let bytes = encode_cbor(&Value::Array(vec![Value::Null; 5]));
    let limits = DecodeLimits {
        max_items: 4,
        ..DecodeLimits::default()
    };
    let err = nosd_protocol::cbor::decode_with_limits(&bytes, limits).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("array has too many items")
    ));
}

#[test]
fn cbor_rejects_declared_length_exceeds_input_limit() {
    // bytes(1_000_000) header but only header bytes present
    let mut bytes = vec![0x5a]; // major 2, ai 26
    bytes.extend_from_slice(&1_000_000u32.to_be_bytes());
    let limits = DecodeLimits {
        max_input: 128,
        ..DecodeLimits::default()
    };
    let err = nosd_protocol::cbor::decode_with_limits(&bytes, limits).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("declared length exceeds input limit")
            | ProtocolError::UnexpectedEof
            | ProtocolError::FrameTooLarge { .. }
    ));
}

#[test]
fn cbor_accepts_float16_float32_float64() {
    // float16 1.5 = 0xf93e00
    let v = decode_cbor(&[0xf9, 0x3e, 0x00]).expect("f16");
    assert_eq!(v, Value::Float(1.5));

    // float32 1.5 = 0xfa3fc00000
    let v = decode_cbor(&[0xfa, 0x3f, 0xc0, 0x00, 0x00]).expect("f32");
    assert_eq!(v, Value::Float(1.5));

    // float64 1.5
    let v = decode_cbor(&[0xfb, 0x3f, 0xf8, 0, 0, 0, 0, 0, 0]).expect("f64");
    assert_eq!(v, Value::Float(1.5));
}

#[test]
fn cbor_roundtrip_large_array_and_map() {
    let mut items = Vec::new();
    for i in 0..1024u64 {
        items.push(Value::object([
            ("id", Value::Unsigned(i)),
            ("name", Value::from(format!("item-{i}"))),
            ("enabled", Value::Bool(i % 2 == 0)),
            ("score", Value::Float(i as f64 * 0.5)),
        ]));
    }
    let value = Value::Array(items);
    let bytes = encode_cbor(&value);
    let decoded = decode_cbor(&bytes).expect("decode large array");
    assert_eq!(decoded, value);
}

#[test]
fn cbor_roundtrip_large_bytes_and_text() {
    let bytes_value = Value::Bytes((0u32..8192).map(|i| (i % 251) as u8).collect());
    roundtrip_value(&bytes_value);

    let text = "汉字🙂".repeat(2048);
    roundtrip_value(&Value::Text(text));
}

#[test]
fn cbor_rejects_broken_map_key_midway() {
    // map(1) but key is a text with declared length 5 and only 2 bytes present
    let bytes = vec![0xa1, 0x65, b'h', b'i'];
    let err = decode_cbor(&bytes).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::UnexpectedEof | ProtocolError::InvalidCbor(_)
    ));
}

#[test]
fn cbor_decode_respects_max_input() {
    let value = Value::Bytes(vec![0u8; 64]);
    let bytes = encode_cbor(&value);
    let limits = DecodeLimits {
        max_input: 8,
        ..DecodeLimits::default()
    };
    let err = nosd_protocol::cbor::decode_with_limits(&bytes, limits).unwrap_err();
    assert!(matches!(err, ProtocolError::FrameTooLarge { .. }));
}

#[test]
fn cbor_rejects_reserved_simple_value() {
    // major 7, ai 24, value 28（未分配简单值）
    let err = decode_cbor(&[0xf8, 0x1c]).unwrap_err();
    assert!(matches!(err, ProtocolError::InvalidCbor(_)));
}

#[test]
fn cbor_rejects_break_code() {
    let err = decode_cbor(&[0xff]).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidCbor("indefinite length is not supported")
    ));
}
