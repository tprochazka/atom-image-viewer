use core_foundation::{
    base::{CFType, TCFType},
    string::{CFString, CFStringRef},
};
use objc2::rc::{Retained, autoreleasepool};
use objc2_local_authentication::LAContext;
use security_framework::passwords::{
    PasswordOptions, delete_generic_password_options, generic_password,
    set_generic_password_options,
};

const ITEM_NOT_FOUND: i32 = -25300;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecUseAuthenticationContext: CFStringRef;
}

fn options(account: &str) -> PasswordOptions {
    let mut options = PasswordOptions::new_generic_password(super::SERVICE, account);
    // SAFETY: We create a fresh context and keep it alive via the query. No
    // authentication is requested or permitted to display UI.
    unsafe {
        let context = LAContext::new();
        context.setInteractionNotAllowed(true);
        // PasswordOptions does not expose a setter for the documented AppKit
        // authentication context. The CF dictionary retains the ObjC object.
        #[allow(deprecated)]
        options.query.push((
            CFString::wrap_under_get_rule(kSecUseAuthenticationContext),
            CFType::wrap_under_get_rule(Retained::as_ptr(&context).cast()),
        ));
    }
    options
}

pub(super) fn read(account: &str) -> anyhow::Result<Option<Vec<u8>>> {
    autoreleasepool(|_| match generic_password(options(account)) {
        Ok(data) => Ok(Some(data)),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(error.into()),
    })
}

pub(super) fn write(account: &str, data: &[u8]) -> anyhow::Result<()> {
    autoreleasepool(|_| Ok(set_generic_password_options(data, options(account))?))
}

pub(super) fn remove(account: &str) -> anyhow::Result<()> {
    autoreleasepool(
        |_| match delete_generic_password_options(options(account)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(error.into()),
        },
    )
}
