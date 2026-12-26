//! Opening at login, the way that the system's own list of login items knows.

use objc2_service_management::{SMAppService, SMAppServiceStatus};

const FRAMEWORK: &str = "ServiceManagement";

pub fn on() -> bool {
    crate::load(FRAMEWORK);
    // SAFETY: plain calls.
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set(on: bool) -> Result<(), String> {
    crate::load(FRAMEWORK);
    // SAFETY: plain calls.
    let result = unsafe {
        let app = SMAppService::mainAppService();
        if on {
            app.registerAndReturnError()
        } else {
            app.unregisterAndReturnError()
        }
    };
    result.map_err(|e| e.localizedDescription().to_string())
}
