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
}
