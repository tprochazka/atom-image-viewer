use std::sync::Mutex;

use security_framework::{
    os::macos::keychain::SecKeychain,
    passwords::{
        PasswordOptions, delete_generic_password_options, generic_password,
        set_generic_password_options,
    },
};

const ITEM_NOT_FOUND: i32 = -25300;
static INTERACTION_GATE: Mutex<()> = Mutex::new(());

fn without_keychain_ui<T>(operation: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    // The file-based Keychain can prompt even with a noninteractive SecItem query.
    // Scope the process-wide setting to our serialized background Keychain calls
    // and preserve a preexisting setting. Touch ID uses LocalAuthentication instead.
    let _gate = INTERACTION_GATE
        .lock()
        .map_err(|_| anyhow::anyhow!("Keychain operation interrupted"))?;
    let _previous = if SecKeychain::user_interaction_allowed()? {
        Some(SecKeychain::disable_user_interaction()?)
    } else {
        None
    };
    operation()
}

fn options(account: &str) -> PasswordOptions {
    PasswordOptions::new_generic_password(super::SERVICE, account)
}

pub(super) fn read(account: &str) -> anyhow::Result<Option<Vec<u8>>> {
    without_keychain_ui(|| match generic_password(options(account)) {
        Ok(data) => Ok(Some(data)),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(error.into()),
    })
}

pub(super) fn write(account: &str, data: &[u8]) -> anyhow::Result<()> {
    without_keychain_ui(|| Ok(set_generic_password_options(data, options(account))?))
}

pub(super) fn remove(account: &str) -> anyhow::Result<()> {
    without_keychain_ui(|| match delete_generic_password_options(options(account)) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
        Err(error) => Err(error.into()),
    })
}
