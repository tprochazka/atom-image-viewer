use core_foundation::{
    base::TCFType,
    string::{CFString, CFStringRef},
};
use security_framework::passwords::{
    PasswordOptions, delete_generic_password_options, generic_password,
    set_generic_password_options,
};

const ITEM_NOT_FOUND: i32 = -25300;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecUseAuthenticationUI: CFStringRef;
    static kSecUseAuthenticationUIFail: CFStringRef;
}

fn options(account: &str) -> PasswordOptions {
    let mut options = PasswordOptions::new_generic_password(super::SERVICE, account);
    // The ad-hoc build uses macOS's file-based keychain. Request that
    // Security return an error if it would otherwise open an unlock dialog.
    // SAFETY: Both symbols are immutable CFStrings owned by Security.framework.
    unsafe {
        // PasswordOptions does not expose a setter for this Security attribute.
        #[allow(deprecated)]
        options.query.push((
            CFString::wrap_under_get_rule(kSecUseAuthenticationUI),
            CFString::wrap_under_get_rule(kSecUseAuthenticationUIFail).as_CFType(),
        ));
    }
    options
}

pub(super) fn read(account: &str) -> anyhow::Result<Option<Vec<u8>>> {
    match generic_password(options(account)) {
        Ok(data) => Ok(Some(data)),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn write(account: &str, data: &[u8]) -> anyhow::Result<()> {
    Ok(set_generic_password_options(data, options(account))?)
}

pub(super) fn remove(account: &str) -> anyhow::Result<()> {
    match delete_generic_password_options(options(account)) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
        Err(error) => Err(error.into()),
    }
}
