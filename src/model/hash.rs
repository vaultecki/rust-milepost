//! Hashes that tie a test result to what was tested (section 8.4).

use std::collections::BTreeMap;
use std::fmt::Write;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::TestDef;

/// A contract as it was read at one point in time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractFile {
    /// Relative to the PM repository.
    pub path: String,
    pub bytes: Vec<u8>,
}

impl TestDef {
    /// Only an explicit timeout is included, never the local default.
    pub fn hash(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.canonical_json());
        finish(hasher)
    }

    /// RFC 8785. The keys are listed in canonical order, `serde_json` escapes
    /// strings as the RFC demands, and the schema limits `timeout` to integers
    /// that are written the same way in JavaScript.
    fn canonical_json(&self) -> String {
        let cmd = Value::from(self.cmd.as_str());
        match self.timeout {
            Some(timeout) => format!(r#"{{"cmd":{cmd},"timeout":{timeout}}}"#),
            None => format!(r#"{{"cmd":{cmd}}}"#),
        }
    }
}

/// `None` without contracts. Path and content are each preceded by their length
/// as 8 bytes (big endian), and repeated paths count once.
pub fn contracts_hash(files: &[ContractFile]) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let files: BTreeMap<&str, &[u8]> = files
        .iter()
        .map(|file| (file.path.as_str(), file.bytes.as_slice()))
        .collect();
    let mut hasher = Sha256::new();
    for part in files
        .into_iter()
        .flat_map(|(path, bytes)| [path.as_bytes(), bytes])
    {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part);
    }
    Some(finish(hasher))
}

fn finish(hasher: Sha256) -> String {
    let mut text = "sha256:".to_owned();
    for byte in hasher.finalize() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(cmd: &str, timeout: Option<u64>) -> TestDef {
        TestDef {
            id: "a".into(),
            cmd: cmd.into(),
            timeout,
        }
    }

    fn file(path: &str, bytes: &str) -> ContractFile {
        ContractFile {
            path: path.into(),
            bytes: bytes.into(),
        }
    }

    #[test]
    fn test_definitions_are_canonical() {
        assert_eq!(test("make", None).canonical_json(), r#"{"cmd":"make"}"#);
        // Only what RFC 8785 lists is escaped; everything else is plain UTF-8.
        assert_eq!(
            test("a\"\\/\u{8}\t\n\u{c}\r\u{1f}\u{7f}ä€😀", Some(120)).canonical_json(),
            "{\"cmd\":\"a\\\"\\\\/\\b\\t\\n\\f\\r\\u001f\u{7f}ä€😀\",\"timeout\":120}"
        );
        // Computed with: printf '{"cmd":"make test","timeout":120}' | sha256sum
        assert_eq!(test("make test", Some(120)).hash(), KNOWN_TEST_HASH);
    }

    #[test]
    fn contracts_hash_is_unambiguous() {
        let (a, b) = (file("contracts/a", "1"), file("contracts/b", "2"));
        let hash = |files: &[&ContractFile]| {
            contracts_hash(&files.iter().copied().cloned().collect::<Vec<_>>())
        };
        assert_eq!(hash(&[]), None);
        assert_eq!(hash(&[&a, &b]), hash(&[&b, &a, &a]));
        assert_ne!(hash(&[&a]), hash(&[&a, &b]));
        assert_ne!(
            hash(&[&file("contracts/a", "1x")]),
            hash(&[&file("contracts/a1", "x")])
        );
        assert_eq!(hash(&[&a]).unwrap(), KNOWN_CONTRACTS_HASH);
    }

    const KNOWN_TEST_HASH: &str =
        "sha256:478ee39f0d52858de5d092041a8dd1173dcb584e1eb3122dc2e5b71aec749437";
    const KNOWN_CONTRACTS_HASH: &str =
        "sha256:a13ba022c8b7f06df721890e515371f61d89f66685434f6854fdafb07d82fdd8";
}
