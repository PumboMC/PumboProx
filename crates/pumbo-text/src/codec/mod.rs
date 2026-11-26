//! One codec for both JSON and NBT: the layout is the same since 1.20.3,
//! only the value types differ (NBT booleans are bytes, mixed lists are
//! wrapped, UUIDs are int arrays).

use std::borrow::Cow;

use pumbo_nbt::{Compound, Tag};
use serde_json::Value;

use crate::raw::{Raw, nbt_list, unwrap_heterogeneous};

mod decode;
mod encode;

pub(crate) use decode::decode;
pub(crate) use encode::encode;

/// Deepest component nesting accepted when reading (children, arguments,
/// separators and hover text all count). Real components stay well below
/// it; the bound keeps the recursive decoder within a small stack.
pub const MAX_DEPTH: usize = 32;

/// Keys that belong to the style or structure rather than the content.
const NON_CONTENT_KEYS: &[&str] = &[
    "type",
    "extra",
    "color",
    "shadow_color",
    "bold",
    "italic",
    "underlined",
    "strikethrough",
    "obfuscated",
    "click_event",
    "clickEvent",
    "hover_event",
    "hoverEvent",
    "insertion",
    "font",
];

/// A JSON or NBT value seen by the codec.
pub(crate) trait Data: Sized + Clone {
    fn string(s: &str) -> Self;
    fn int(v: i32) -> Self;
    fn boolean(v: bool) -> Self;
    fn list(items: Vec<Self>) -> Self;
    fn map(entries: Vec<(String, Self)>) -> Self;
    fn uuid(v: [i32; 4]) -> Self;
    fn from_raw(raw: &Raw) -> Self;

    fn to_raw(&self) -> Raw;
    fn as_str(&self) -> Option<&str>;
    fn as_f64(&self) -> Option<f64>;
    fn as_bool(&self) -> Option<bool>;
    /// List elements (NBT wrappers removed, numeric arrays as numbers).
    fn items(&self) -> Option<Vec<Cow<'_, Self>>>;
    fn get(&self, key: &str) -> Option<&Self>;
    fn entries(&self) -> Option<Vec<(&str, &Self)>>;
}

impl Data for Value {
    fn string(s: &str) -> Self {
        Value::String(s.to_string())
    }
    fn int(v: i32) -> Self {
        Value::from(v)
    }
    fn boolean(v: bool) -> Self {
        Value::Bool(v)
    }
    fn list(items: Vec<Self>) -> Self {
        Value::Array(items)
    }
    fn map(entries: Vec<(String, Self)>) -> Self {
        Value::Object(entries.into_iter().collect())
    }
    fn uuid(v: [i32; 4]) -> Self {
        Value::Array(v.iter().map(|x| Value::from(*x)).collect())
    }
    fn from_raw(raw: &Raw) -> Self {
        raw.to_json()
    }
    fn to_raw(&self) -> Raw {
        Raw::Json(self.clone())
    }
    fn as_str(&self) -> Option<&str> {
        self.as_str()
    }
    fn as_f64(&self) -> Option<f64> {
        self.as_f64()
    }
    fn as_bool(&self) -> Option<bool> {
        self.as_bool()
    }
    fn items(&self) -> Option<Vec<Cow<'_, Self>>> {
        self.as_array()
            .map(|a| a.iter().map(Cow::Borrowed).collect())
    }
    fn get(&self, key: &str) -> Option<&Self> {
        self.as_object().and_then(|m| m.get(key))
    }
    fn entries(&self) -> Option<Vec<(&str, &Self)>> {
        self.as_object()
            .map(|m| m.iter().map(|(k, v)| (k.as_str(), v)).collect())
    }
}

impl Data for Tag {
    fn string(s: &str) -> Self {
        Tag::String(s.to_string())
    }
    fn int(v: i32) -> Self {
        Tag::Int(v)
    }
    fn boolean(v: bool) -> Self {
        Tag::Byte(i8::from(v))
    }
    fn list(items: Vec<Self>) -> Self {
        Tag::List(nbt_list(items))
    }
    fn map(entries: Vec<(String, Self)>) -> Self {
        Tag::Compound(Compound(entries))
    }
    fn uuid(v: [i32; 4]) -> Self {
        Tag::IntArray(v.to_vec())
    }
    fn from_raw(raw: &Raw) -> Self {
        raw.to_nbt()
    }
    fn to_raw(&self) -> Raw {
        Raw::Nbt(self.clone())
    }
    fn as_str(&self) -> Option<&str> {
        Tag::as_str(self)
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            Tag::Byte(v) => Some(f64::from(*v)),
            Tag::Short(v) => Some(f64::from(*v)),
            Tag::Int(v) => Some(f64::from(*v)),
            Tag::Long(v) => Some(*v as f64),
            Tag::Float(v) => Some(f64::from(*v)),
            Tag::Double(v) => Some(*v),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Tag::Byte(v) => Some(*v != 0),
            _ => self.as_f64().map(|v| v != 0.0),
        }
    }
    fn items(&self) -> Option<Vec<Cow<'_, Self>>> {
        let owned = |t: Tag| Cow::Owned(t);
        match self {
            Tag::List(l) => Some(
                l.items
                    .iter()
                    .map(|t| Cow::Borrowed(unwrap_heterogeneous(t)))
                    .collect(),
            ),
            Tag::ByteArray(v) => Some(v.iter().map(|b| owned(Tag::Byte(*b as i8))).collect()),
            Tag::IntArray(v) => Some(v.iter().map(|x| owned(Tag::Int(*x))).collect()),
            Tag::LongArray(v) => Some(v.iter().map(|x| owned(Tag::Long(*x))).collect()),
            _ => None,
        }
    }
    fn get(&self, key: &str) -> Option<&Self> {
        self.as_compound().and_then(|c| c.get(key))
    }
    fn entries(&self) -> Option<Vec<(&str, &Self)>> {
        self.as_compound().map(|c| c.iter().collect())
    }
}
