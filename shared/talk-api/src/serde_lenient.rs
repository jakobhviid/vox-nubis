//! Nextcloud is PHP, and PHP's JSON has habits a strict reader trips on: an empty map is sent as `[]`, and an
//! identifier may come as a number or a string. These read what is sent.

use serde::de::{DeserializeOwned, Deserializer};
use serde::Deserialize;
use std::collections::BTreeMap;

/// A map that may arrive as `[]` (PHP's empty array) or `null`.
pub(crate) fn map_or_empty<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: Deserializer<'de>,
    V: DeserializeOwned,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum MapOrList<V> {
        Map(BTreeMap<String, V>),
        List(Vec<serde_json::Value>),
        Null(()),
    }
    match MapOrList::<V>::deserialize(deserializer)? {
        MapOrList::Map(map) => Ok(map),
        MapOrList::List(list) if list.is_empty() => Ok(BTreeMap::new()),
        MapOrList::List(_) => Err(serde::de::Error::custom("expected a map, got a non-empty list")),
        MapOrList::Null(()) => Ok(BTreeMap::new()),
    }
}

/// An object that may arrive as `[]` (PHP's empty array) when there is none: `None` then.
pub(crate) fn object_or_empty<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match &value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Array(list) if list.is_empty() => Ok(None),
        _ => serde_json::from_value(value).map(Some).map_err(serde::de::Error::custom),
    }
}

/// A string that may arrive as a number.
pub(crate) fn string_or_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(text) => Ok(text),
        serde_json::Value::Number(number) => Ok(number.to_string()),
        serde_json::Value::Null => Ok(String::new()),
        other => Err(serde::de::Error::custom(format!("expected a string or number, got {other}"))),
    }
}

/// A string that is `None` when empty or absent (`referenceId` is `""` on messages sent without one).
pub(crate) fn non_empty_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value: Option<String> = Option::deserialize(deserializer)?;
    Ok(value.filter(|text| !text.is_empty()))
}

/// Reads an answer's data, and where that fails, reads it again with every key sent as `null` left out, so a field
/// Talk sends as `null` takes its default as if it were missing (Talk leaves keys out in some answers and sends them
/// as `null` in others). The first error is the one returned.
pub(crate) fn from_value<T: DeserializeOwned>(mut value: serde_json::Value) -> Result<T, serde_json::Error> {
    match T::deserialize(&value) {
        Ok(read) => Ok(read),
        Err(error) => {
            if !drop_nulls(&mut value) {
                return Err(error);
            }
            T::deserialize(&value).map_err(|_| error)
        }
    }
}

/// Takes `null` values out of objects, at any depth; true when there were any.
fn drop_nulls(value: &mut serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => {
            let before = map.len();
            map.retain(|_, inner| !inner.is_null());
            let mut dropped = map.len() != before;
            for inner in map.values_mut() {
                dropped |= drop_nulls(inner);
            }
            dropped
        }
        serde_json::Value::Array(list) => list.iter_mut().fold(false, |dropped, inner| drop_nulls(inner) | dropped),
        _ => false,
    }
}

/// A list read item by item ([`from_value`] each): an item that cannot be read is left out, rather than the whole
/// list failing for one conversation, participant or message of a shape not foreseen. `null` reads as an empty list,
/// and an object (PHP's array with keys that are not 0, 1, 2...) as a list of its values.
#[derive(Debug)]
pub(crate) struct EachOrSkip<T>(pub Vec<T>);

impl<'de, T: DeserializeOwned> Deserialize<'de> for EachOrSkip<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let items = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Array(items) => items,
            serde_json::Value::Object(map) => map.into_iter().map(|(_, item)| item).collect(),
            serde_json::Value::Null => Vec::new(),
            other => return Err(serde::de::Error::custom(format!("expected a list, got {other}"))),
        };
        Ok(EachOrSkip(items.into_iter().filter_map(|item| from_value(item).ok()).collect()))
    }
}

/// [`EachOrSkip`] for a field: `#[serde(default, deserialize_with = "each_or_skip")]`.
pub(crate) fn each_or_skip<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    EachOrSkip::deserialize(deserializer).map(|each| each.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Holder {
        #[serde(deserialize_with = "map_or_empty", default)]
        map: BTreeMap<String, u32>,
        #[serde(deserialize_with = "string_or_number", default)]
        id: String,
        #[serde(deserialize_with = "object_or_empty", default)]
        object: Option<BTreeMap<String, u32>>,
    }

    #[test]
    fn reads_phps_habits() {
        let holder: Holder = serde_json::from_str(r#"{"map":[],"id":42,"object":[]}"#).unwrap();
        assert!(holder.map.is_empty());
        assert_eq!(holder.id, "42");
        assert!(holder.object.is_none());
        let holder: Holder = serde_json::from_str(r#"{"map":{"a":1},"id":"x","object":{"b":2}}"#).unwrap();
        assert_eq!(holder.map["a"], 1);
        assert_eq!(holder.object.unwrap()["b"], 2);
    }

    #[derive(Debug, Deserialize)]
    struct Item {
        id: u32,
        #[serde(default)]
        name: String,
        #[serde(default)]
        inner: Option<Inner>,
    }

    #[derive(Debug, Deserialize)]
    struct Inner {
        #[serde(default)]
        count: u32,
    }

    #[test]
    fn a_null_reads_as_missing_only_where_it_would_fail() {
        let item: Item = from_value(serde_json::json!({"id": 1, "name": null, "inner": {"count": null}})).unwrap();
        assert_eq!((item.id, item.name.as_str(), item.inner.unwrap().count), (1, "", 0));
        assert!(from_value::<Item>(serde_json::json!({"id": null})).is_err(), "a key that must be there still must");
    }

    #[test]
    fn a_list_keeps_the_items_it_can_read() {
        let list: EachOrSkip<Item> = serde_json::from_str(r#"[{"id":1},{"id":"two"},{"id":3,"name":null}]"#).unwrap();
        assert_eq!(list.0.iter().map(|item| item.id).collect::<Vec<_>>(), vec![1, 3]);
        let list: EachOrSkip<Item> = serde_json::from_str(r#"{"0":{"id":1},"2":{"id":2}}"#).unwrap();
        assert_eq!(list.0.len(), 2, "PHP's array with gaps in its keys");
        assert!(serde_json::from_str::<EachOrSkip<Item>>("null").unwrap().0.is_empty());
        assert!(serde_json::from_str::<EachOrSkip<Item>>("3").is_err());
    }
}
