use std::{sync::mpsc, time::Duration};

use block2::RcBlock;
use objc2::{rc::autoreleasepool, runtime::Bool};
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LABiometryType, LAContext, LAPolicy};

pub(crate) fn touch_id_verify(reason: &str) -> bool {
    autoreleasepool(|_| {
        // This runs on the authentication worker. LocalAuthentication delivers its reply
        // on a private queue; its context must stay alive until the user finishes.
        unsafe {
            let context = LAContext::new();
            let policy = LAPolicy::DeviceOwnerAuthenticationWithBiometrics;
            if context.canEvaluatePolicy_error(policy).is_err()
                || context.biometryType() != LABiometryType::TouchID
            {
                return false;
            }
            // The application PIN is the fallback, so avoid a second password prompt.
            context.setLocalizedFallbackTitle(Some(&NSString::from_str("")));
            let (send, receive) = mpsc::sync_channel(1);
            let reply = RcBlock::new(move |success: Bool, _: *mut NSError| {
                let _ = send.try_send(success.as_bool());
            });
            context.evaluatePolicy_localizedReason_reply(
                policy,
                &NSString::from_str(reason),
                &reply,
            );
            let verified = receive
                .recv_timeout(Duration::from_secs(120))
                .unwrap_or(false);
            context.invalidate();
            verified
        }
    })
}
