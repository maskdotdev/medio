//! Open at login, through macOS's Service Management (`SMAppService.mainAppService`). Only the
//! bundled Medio.app can register; a bare binary hears that it isn't found.

/// Where Medio stands with Login Items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    Off,
    On,
    /// Registered, but the user turned it off in System Settings › General › Login Items.
    NeedsApproval,
    /// Not the bundled app (a development build), so macOS can't register it.
    Unavailable,
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Login;
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::NSString;

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    fn service() -> Option<*mut AnyObject> {
        let class = AnyClass::get(c"SMAppService")?;
        let service: *mut AnyObject = unsafe { msg_send![class, mainAppService] };
        (!service.is_null()).then_some(service)
    }

    pub fn status() -> Login {
        let Some(service) = service() else { return Login::Unavailable };
        // SMAppServiceStatus: NotRegistered, Enabled, RequiresApproval, NotFound.
        let status: isize = unsafe { msg_send![service, status] };
        match status {
            1 => Login::On,
            2 => Login::NeedsApproval,
            3 => Login::Unavailable,
            _ => Login::Off,
        }
    }

    pub fn set(on: bool) -> Result<Login, String> {
        let service = service().ok_or("This version of macOS can’t open apps at login.")?;
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let ok: Bool = unsafe {
            if on { msg_send![service, registerAndReturnError: &mut error] } else { msg_send![service, unregisterAndReturnError: &mut error] }
        };
        if ok.as_bool() {
            return Ok(status());
        }
        if error.is_null() {
            return Err("macOS didn’t say why.".into());
        }
        let text: *const NSString = unsafe { msg_send![error, localizedDescription] };
        Err(if text.is_null() { "macOS didn’t say why.".into() } else { unsafe { (*text).to_string() } })
    }

    /// Opens System Settings at Login Items, where a login item the user turned off goes back on.
    pub fn open_settings() {
        if let Some(class) = AnyClass::get(c"SMAppService") {
            let _: () = unsafe { msg_send![class, openSystemSettingsLoginItems] };
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::{open_settings, set, status};

#[cfg(not(target_os = "macos"))]
pub fn status() -> Login {
    Login::Unavailable
}

#[cfg(not(target_os = "macos"))]
pub fn set(_: bool) -> Result<Login, String> {
    Err("Open at login needs macOS.".into())
}

#[cfg(not(target_os = "macos"))]
pub fn open_settings() {}
