use std::io;
use std::path::{Path, PathBuf};

use crate::model::{ContractFile, ContractPathError, check_contract_path};

#[derive(Debug, thiserror::Error)]
pub enum ContractError {
    #[error("contract '{contract}': {source}")]
    Path {
        contract: String,
        source: ContractPathError,
    },
    #[error("contract '{contract}': {} is a symlink", path.display())]
    Symlink { contract: String, path: PathBuf },
    #[error("contract '{contract}' is not a regular file")]
    NotAFile { contract: String },
    #[error("contract '{contract}': {source}")]
    Io { contract: String, source: io::Error },
}

/// Reads all contracts of a task.
pub fn read_contracts(
    root: &Path,
    contracts: &[String],
) -> Result<Vec<ContractFile>, ContractError> {
    let read = |contract: &String| {
        let path = resolve_contract(root, contract)?;
        let bytes = std::fs::read(path).map_err(|source| ContractError::Io {
            contract: contract.clone(),
            source,
        })?;
        Ok(ContractFile {
            path: contract.clone(),
            bytes,
        })
    };
    contracts.iter().map(read).collect()
}

/// Returns the location of a contract after checking all rules of section 8.3.
/// No component below `root` may be a symlink.
pub fn resolve_contract(root: &Path, contract: &str) -> Result<PathBuf, ContractError> {
    let contract_name = || contract.to_owned();
    check_contract_path(contract).map_err(|source| ContractError::Path {
        contract: contract_name(),
        source,
    })?;

    let mut path = root.to_owned();
    let mut is_file = false;
    for part in contract.split('/') {
        path.push(part);
        let metadata = path
            .symlink_metadata()
            .map_err(|source| ContractError::Io {
                contract: contract_name(),
                source,
            })?;
        if metadata.is_symlink() {
            return Err(ContractError::Symlink {
                contract: contract_name(),
                path,
            });
        }
        is_file = metadata.is_file();
    }
    if is_file {
        Ok(path)
    } else {
        Err(ContractError::NotAFile {
            contract: contract_name(),
        })
    }
}
