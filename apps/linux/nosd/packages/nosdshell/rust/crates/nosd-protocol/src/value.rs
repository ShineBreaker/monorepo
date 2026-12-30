use std::collections::BTreeMap;

/// CBOR 值的有界内存表示。
///
/// 该类型只覆盖 nosd-protocol 需要的 RFC 8949 子集：
/// Null、Bool、整数、Float、Bytes、Text、Array、Map。
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// 非负整数（CBOR major type 0）。
    Unsigned(u64),
    /// 负整数，语义为 CBOR major type 1 的 -1-n。
    ///
    /// 例如 `-1` 存为 `0`，`-10` 存为 `9`。
    Negative(u64),
    /// IEEE 754 双精度浮点（CBOR major type 7, ai 27）。
    Float(f64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    /// 保留插入顺序的键值对列表。
    ///
    /// CBOR map 的键可以是任意 CBOR 类型；协议消息通常使用文本键。
    Map(Vec<(Value, Value)>),
}

impl Value {
    /// 将文本键值对构造成 map。
    pub fn object<I, K>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        Self::Map(
            entries
                .into_iter()
                .map(|(k, v)| (Self::Text(k.into()), v))
                .collect(),
        )
    }

    /// 按文本键查找 map 值。
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Map(entries) => entries.iter().find_map(|(k, v)| match k {
                Self::Text(s) if s == key => Some(v),
                _ => None,
            }),
            _ => None,
        }
    }

    /// 按文本键取字符串。
    pub fn as_str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// 按文本键取 u64。
    pub fn as_u64(&self, key: &str) -> Option<u64> {
        match self.get(key)? {
            Self::Unsigned(n) => Some(*n),
            _ => None,
        }
    }

    /// 按文本键取 i64（接受 Unsigned/Negative）。
    pub fn as_i64(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Self::Unsigned(n) => i64::try_from(*n).ok(),
            Self::Negative(n) => {
                // value = -1 - n
                if *n <= (i64::MAX as u64) {
                    Some(-1i64 - (*n as i64))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// 按文本键取 bool。
    pub fn as_bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// 按文本键取数组。
    pub fn as_array(&self, key: &str) -> Option<&[Value]> {
        match self.get(key)? {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    /// 按文本键取 map。
    pub fn as_map(&self, key: &str) -> Option<&[(Value, Value)]> {
        match self.get(key)? {
            Self::Map(entries) => Some(entries.as_slice()),
            _ => None,
        }
    }

    /// 将文本 map 转为 BTreeMap（仅文本键，重复键以后者覆盖）。
    pub fn to_string_map(&self) -> Option<BTreeMap<String, Value>> {
        let Self::Map(entries) = self else {
            return None;
        };
        let mut out = BTreeMap::new();
        for (k, v) in entries {
            let Self::Text(key) = k else {
                return None;
            };
            out.insert(key.clone(), v.clone());
        }
        Some(out)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<u64> for Value {
    fn from(value: u64) -> Self {
        Self::Unsigned(value)
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Self {
        Self::Unsigned(u64::from(value))
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        if value >= 0 {
            Self::Unsigned(value as u64)
        } else {
            // -1-n = value => n = -1-value
            Self::Negative((-1i64 - value) as u64)
        }
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Self::from(i64::from(value))
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<Vec<u8>> for Value {
    fn from(value: Vec<u8>) -> Self {
        Self::Bytes(value)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(value: Vec<T>) -> Self {
        Self::Array(value.into_iter().map(Into::into).collect())
    }
}
