use super::Result;

pub type Map<T> = std::collections::BTreeMap<String, T>;

pub fn map_new<T>() -> Map<T> {
    Map::new()
}
pub fn map_put<T>(map: &mut Map<T>, key: &str, value: T) -> Option<T> {
    map.insert(key.to_owned(), value)
}
pub fn map_get<T: Clone>(map: &Map<T>, key: &str) -> Option<T> {
    map.get(key).cloned()
}
pub fn map_has<T>(map: &Map<T>, key: &str) -> bool {
    map.contains_key(key)
}
pub fn map_remove<T>(map: &mut Map<T>, key: &str) -> Option<T> {
    map.remove(key)
}
pub fn map_len<T>(map: &Map<T>) -> i64 {
    map.len() as i64
}
pub fn map_keys<T>(map: &Map<T>) -> Vec<String> {
    map.keys().cloned().collect()
}
pub fn map_clear<T>(map: &mut Map<T>) {
    map.clear();
}

pub fn map_add(map: &mut Map<i64>, key: &str, delta: i64) -> Result<i64> {
    if let Some(total) = map.get_mut(key) {
        *total = total
            .checked_add(delta)
            .ok_or("Estouro na soma por chave")?;
        Ok(*total)
    } else {
        map.insert(key.to_owned(), delta);
        Ok(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_preserves_totals() {
        let mut m = map_new();
        for (key, limit, delta) in [("a", i64::MIN, -1), ("á", i64::MAX, 1)] {
            assert_eq!(map_add(&mut m, key, limit), Ok(limit));
            assert!(map_add(&mut m, key, delta).is_err());
            assert_eq!(map_get(&m, key), Some(limit));
        }
        assert_eq!(map_keys(&m), ["a", "á"]);
    }

    #[test]
    fn lookup_returns_independent_copy() {
        let mut m = map_new();
        assert_eq!(map_put(&mut m, "", vec![1]), None);
        let mut copy = map_get(&m, "").unwrap();
        copy.push(2);
        assert_eq!(map_remove(&mut m, ""), Some(vec![1]));
        assert_eq!(map_remove(&mut m, ""), None);
    }
}
