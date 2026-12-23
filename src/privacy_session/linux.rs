use secret_service::{EncryptionType, blocking::SecretService};
use std::collections::HashMap;

fn attributes(account: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", super::SERVICE), ("profile", account)])
}

pub(super) fn read(account: &str) -> anyhow::Result<Option<Vec<u8>>> {
    let service = SecretService::connect(EncryptionType::Dh)?;
    let collection = service.get_default_collection()?;
    anyhow::ensure!(!collection.is_locked()?, "The credential store is locked");
    let mut items = collection.search_items(attributes(account))?.into_iter();
    let Some(item) = items.next() else {
        return Ok(None);
    };
    anyhow::ensure!(
        items.next().is_none() && !item.is_locked()?,
        "Invalid credential store entry"
    );
    Ok(Some(item.get_secret()?))
}

pub(super) fn write(account: &str, data: &[u8]) -> anyhow::Result<()> {
    let service = SecretService::connect(EncryptionType::Dh)?;
    let collection = service.get_default_collection()?;
    anyhow::ensure!(!collection.is_locked()?, "The credential store is locked");
    collection.create_item(
        "ATom Image Viewer remembered access",
        attributes(account),
        data,
        true,
        "application/octet-stream",
    )?;
    Ok(())
}

pub(super) fn remove(account: &str) -> anyhow::Result<()> {
    let service = SecretService::connect(EncryptionType::Dh)?;
    let collection = service.get_default_collection()?;
    anyhow::ensure!(!collection.is_locked()?, "The credential store is locked");
    for item in collection.search_items(attributes(account))? {
        anyhow::ensure!(!item.is_locked()?, "The credential store is locked");
        item.delete()?;
    }
    Ok(())
}
