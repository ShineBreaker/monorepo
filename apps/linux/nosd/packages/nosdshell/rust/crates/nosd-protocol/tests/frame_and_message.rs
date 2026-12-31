use std::io::Cursor;

use nosd_protocol::{
    decode_frame, decode_frame_with_limits, decode_message, encode_frame, encode_message,
    read_frame, read_message, write_frame, write_message, Call, DecodeLimits, Event, Hello,
    ListDeltaMsg, ListOp, Message, PatchMsg, ProtocolError, Reply, Snapshot, Topics, Value,
    Welcome, MAX_FRAME_LEN, PROTOCOL_VERSION,
};

#[test]
fn frame_roundtrip_value() {
    let value = Value::object([
        ("type", Value::from("hello")),
        ("proto", Value::Unsigned(PROTOCOL_VERSION)),
        ("client", Value::from("shell")),
        ("pid", Value::Unsigned(1234)),
    ]);
    let frame = encode_frame(&value).expect("encode frame");
    let decoded = decode_frame(&frame).expect("decode frame");
    assert_eq!(decoded, value);
}

#[test]
fn frame_roundtrip_stream() {
    let value = Value::object([("ok", Value::Bool(true))]);
    let mut buf = Vec::new();
    write_frame(&mut buf, &value).expect("write");
    let mut cursor = Cursor::new(buf);
    let decoded = read_frame(&mut cursor).expect("read");
    assert_eq!(decoded, value);
}

#[test]
fn frame_rejects_zero_length() {
    let bytes = 0u32.to_le_bytes();
    let err = decode_frame(&bytes).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidFrame("frame payload length is zero")
    ));
}

#[test]
fn frame_rejects_oversized_length() {
    let len = (MAX_FRAME_LEN as u32) + 1;
    let mut bytes = len.to_le_bytes().to_vec();
    bytes.extend(std::iter::repeat_n(0u8, 8));
    let err = decode_frame(&bytes).unwrap_err();
    assert!(matches!(err, ProtocolError::FrameTooLarge { .. }));
}

#[test]
fn frame_rejects_length_mismatch() {
    let value = Value::Null;
    let mut frame = encode_frame(&value).expect("encode");
    frame.pop(); // 截断 payload
    let err = decode_frame(&frame).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidFrame("input length does not match frame header")
            | ProtocolError::UnexpectedEof
    ));
}

#[test]
fn frame_rejects_truncated_header() {
    let err = decode_frame(&[0x01, 0x00]).unwrap_err();
    assert!(matches!(err, ProtocolError::UnexpectedEof));
}

#[test]
fn frame_rejects_invalid_cbor_payload() {
    // len=1, payload=0xff (break, invalid as top-level value)
    let mut bytes = 1u32.to_le_bytes().to_vec();
    bytes.push(0xff);
    let err = decode_frame(&bytes).unwrap_err();
    assert!(matches!(err, ProtocolError::InvalidCbor(_)));
}

#[test]
fn frame_read_rejects_eof_mid_payload() {
    let value = Value::Text("hello".to_owned());
    let frame = encode_frame(&value).expect("encode");
    let truncated = &frame[..frame.len() - 2];
    let mut cursor = Cursor::new(truncated);
    let err = read_frame(&mut cursor).unwrap_err();
    assert!(matches!(err, ProtocolError::Io(_)));
}

#[test]
fn frame_decode_with_limits_rejects_large_payload() {
    let value = Value::Text("x".repeat(128));
    let frame = encode_frame(&value).expect("encode");
    let limits = DecodeLimits {
        max_input: 32,
        ..DecodeLimits::default()
    };
    let err = decode_frame_with_limits(&frame, limits).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::FrameTooLarge { .. } | ProtocolError::InvalidCbor(_)
    ));
}

fn roundtrip_message(msg: &Message) {
    let bytes = encode_message(msg).expect("encode message");
    let decoded = decode_message(&bytes).expect("decode message");
    assert_eq!(&decoded, msg);

    let mut buf = Vec::new();
    write_message(&mut buf, msg).expect("write message");
    let mut cursor = Cursor::new(buf);
    let decoded2 = read_message(&mut cursor).expect("read message");
    assert_eq!(&decoded2, msg);
}

#[test]
fn message_roundtrip_hello_welcome() {
    roundtrip_message(&Message::Hello(Hello {
        proto: PROTOCOL_VERSION,
        client: "shell".to_owned(),
        pid: 42,
    }));
    roundtrip_message(&Message::Welcome(Welcome {
        proto: PROTOCOL_VERSION,
        version: "0.1.0".to_owned(),
        capabilities: Value::Array(vec![Value::from("network"), Value::from("sysstat")]),
    }));
}

#[test]
fn message_roundtrip_sub_unsub() {
    roundtrip_message(&Message::Sub(Topics {
        topics: vec!["network.wifi_list".to_owned(), "sysstat".to_owned()],
    }));
    roundtrip_message(&Message::Unsub(Topics { topics: vec![] }));
}

#[test]
fn message_roundtrip_snapshot_patch() {
    roundtrip_message(&Message::Snapshot(Snapshot {
        topic: "sysstat".to_owned(),
        rev: 7,
        state: Value::object([
            ("cpuPercent", Value::Float(12.5)),
            ("memUsedMb", Value::Unsigned(2048)),
        ]),
    }));
    roundtrip_message(&Message::Patch(PatchMsg {
        topic: "network".to_owned(),
        rev: 8,
        fields: Value::object([("connected", Value::Bool(true))]),
    }));
}

#[test]
fn message_roundtrip_list_delta() {
    roundtrip_message(&Message::ListDelta(ListDeltaMsg {
        topic: "network.wifi_list".to_owned(),
        rev: 9,
        ops: vec![
            ListOp::Reset {
                rows: vec![Value::object([("key", Value::from("ap1"))])],
            },
            ListOp::Upsert {
                key: "ap2".to_owned(),
                index: Some(1),
                row: Value::object([("ssid", Value::from("office"))]),
            },
            ListOp::Remove {
                key: "ap1".to_owned(),
            },
            ListOp::Move {
                key: "ap2".to_owned(),
                index: 0,
            },
            ListOp::Patch {
                key: "ap2".to_owned(),
                fields: Value::object([("signal", Value::Unsigned(78))]),
            },
        ],
    }));
}

#[test]
fn message_roundtrip_call_reply_event() {
    roundtrip_message(&Message::Call(Call {
        id: 100,
        method: "network.connect".to_owned(),
        args: Value::object([("ssid", Value::from("office"))]),
    }));
    roundtrip_message(&Message::Reply(Reply {
        id: 100,
        ok: true,
        result: Some(Value::object([("status", Value::from("ok"))])),
        error: None,
    }));
    roundtrip_message(&Message::Reply(Reply {
        id: 101,
        ok: false,
        result: None,
        error: Some("not found".to_owned()),
    }));
    roundtrip_message(&Message::Event(Event {
        topic: "toast".to_owned(),
        name: "show".to_owned(),
        payload: Value::object([("text", Value::from("已连接"))]),
    }));
}

#[test]
fn message_rejects_unknown_type() {
    let value = Value::object([("type", Value::from("wat"))]);
    let err = Message::from_value(&value).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidMessage("unknown message type")
    ));
}

#[test]
fn message_rejects_missing_required_field() {
    let value = Value::object([
        ("type", Value::from("hello")),
        ("proto", Value::Unsigned(1)),
    ]);
    let err = Message::from_value(&value).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidMessage("missing required field")
    ));
}

#[test]
fn message_rejects_wrong_field_type() {
    let value = Value::object([
        ("type", Value::from("hello")),
        ("proto", Value::from("1")),
        ("client", Value::from("shell")),
        ("pid", Value::Unsigned(1)),
    ]);
    let err = Message::from_value(&value).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidMessage("field must be unsigned integer")
    ));
}

#[test]
fn message_rejects_unknown_list_op() {
    let value = Value::object([
        ("type", Value::from("list_delta")),
        ("topic", Value::from("t")),
        ("rev", Value::Unsigned(1)),
        (
            "ops",
            Value::Array(vec![Value::object([("op", Value::from("explode"))])]),
        ),
    ]);
    let err = Message::from_value(&value).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidMessage("unknown list op")
    ));
}

#[test]
fn message_list_patch_accepts_row_alias() {
    let value = Value::object([
        ("type", Value::from("list_delta")),
        ("topic", Value::from("t")),
        ("rev", Value::Unsigned(1)),
        (
            "ops",
            Value::Array(vec![Value::object([
                ("op", Value::from("patch")),
                ("key", Value::from("k1")),
                ("row", Value::object([("x", Value::Unsigned(1))])),
            ])]),
        ),
    ]);
    let msg = Message::from_value(&value).expect("decode");
    match msg {
        Message::ListDelta(d) => match &d.ops[0] {
            ListOp::Patch { key, fields } => {
                assert_eq!(key, "k1");
                assert_eq!(fields.get("x"), Some(&Value::Unsigned(1)));
            }
            other => panic!("unexpected op: {other:?}"),
        },
        other => panic!("unexpected msg: {other:?}"),
    }
}

#[test]
fn frame_rejects_trailing_bytes_after_frame() {
    let value = Value::Null;
    let mut frame = encode_frame(&value).expect("encode");
    frame.push(0x00);
    let err = decode_frame(&frame).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidFrame("input length does not match frame header")
    ));
}

#[test]
fn frame_read_leaves_following_bytes_unconsumed() {
    let v1 = Value::Unsigned(1);
    let v2 = Value::Unsigned(2);
    let mut buf = Vec::new();
    write_frame(&mut buf, &v1).expect("write v1");
    write_frame(&mut buf, &v2).expect("write v2");
    let mut cursor = Cursor::new(buf);
    let a = read_frame(&mut cursor).expect("read v1");
    let b = read_frame(&mut cursor).expect("read v2");
    assert_eq!(a, v1);
    assert_eq!(b, v2);
    assert_eq!(cursor.position() as usize, cursor.get_ref().len());
}

#[test]
fn message_rejects_non_map_top_level() {
    let frame = encode_frame(&Value::Array(vec![Value::Unsigned(1)])).expect("encode");
    let err = decode_message(&frame).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::InvalidMessage("missing required field")
    ));
}

#[test]
fn message_reply_without_optional_fields_roundtrips() {
    let msg = Message::Reply(Reply {
        id: 7,
        ok: true,
        result: None,
        error: None,
    });
    roundtrip_message(&msg);
}
