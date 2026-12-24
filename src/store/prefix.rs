use crate::model::Id;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrefixError {
    #[error("no id starts with '{0}'")]
    NotFound(String),
    #[error("'{prefix}' is ambiguous: {}", list(matches))]
    Ambiguous { prefix: String, matches: Vec<Id> },
}

fn list(ids: &[Id]) -> String {
    let ids: Vec<String> = ids.iter().map(Id::to_string).collect();
    ids.join(", ")
}

/// Finds the only id that starts with `prefix`. Case and hyphens do not matter.
pub fn resolve_prefix(prefix: &str, ids: impl IntoIterator<Item = Id>) -> Result<Id, PrefixError> {
    let wanted = compact(prefix);
    if wanted.is_empty() {
        return Err(PrefixError::NotFound(prefix.to_owned()));
    }
    let mut matches: Vec<Id> = ids
        .into_iter()
        .filter(|id| compact(&id.to_string()).starts_with(&wanted))
        .collect();
    matches.sort();
    matches.dedup();
    match matches.as_slice() {
        [] => Err(PrefixError::NotFound(prefix.to_owned())),
        [id] => Ok(*id),
        _ => Err(PrefixError::Ambiguous {
            prefix: prefix.to_owned(),
            matches,
        }),
    }
}

fn compact(text: &str) -> String {
    text.replace('-', "").to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes() {
        let a: Id = "0193a5c2-7d4e-7b8a-9a0e-5c2b7e1d6f34".parse().unwrap();
        let b: Id = "0193a5c2-7d4f-7b8a-9a0e-5c2b7e1d6f34".parse().unwrap();
        let resolve = |prefix: &str| resolve_prefix(prefix, [b, a]);

        assert_eq!(resolve("0193a5c2-7d4e"), Ok(a));
        assert_eq!(resolve("0193A5C27D4F"), Ok(b));
        assert_eq!(resolve(&a.to_string()), Ok(a));
        assert_eq!(
            resolve("0193a5c2"),
            Err(PrefixError::Ambiguous {
                prefix: "0193a5c2".into(),
                matches: vec![a, b],
            })
        );
        for missing in ["ff", "", "-", "not an id"] {
            assert_eq!(resolve(missing), Err(PrefixError::NotFound(missing.into())));
        }

        let message = resolve("0193a5c2").unwrap_err().to_string();
        assert!(message.contains(&a.to_string()) && message.contains(&b.to_string()));
    }
}
