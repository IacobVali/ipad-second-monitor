//! Windows' mobile hotspot.
use crate::words::t;
use crate::say;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::{
    Networking::{
        Connectivity::NetworkInformation,
        NetworkOperators::{
            NetworkOperatorTetheringManager as Manager, TetheringOperationStatus, TetheringOperationalState,
        },
    },
    core::Result,
};

static STARTED: AtomicBool = AtomicBool::new(false);
static KEPT_AWAKE: AtomicBool = AtomicBool::new(false);
static SHARED: AtomicBool = AtomicBool::new(false);

fn manager() -> Result<Manager> {
    // Windows shares a connection, so there is no hotspot without one.
    Manager::CreateFromConnectionProfile(&NetworkInformation::GetInternetConnectionProfile()?)
}

/// Whether it was on when [`look`] last asked Windows.
pub fn shared() -> bool {
    SHARED.load(Relaxed)
}

pub fn look() {
    SHARED.store(is_on().unwrap_or(false), Relaxed);
}

pub fn is_on() -> Result<bool> {
    Ok(manager()?.TetheringOperationalState()? == TetheringOperationalState::On)
}

pub fn start() -> std::result::Result<(), String> {
    let text = |e: windows::core::Error| say!("The hotspot could not start: {}", e.message());
    let manager = manager().map_err(|_| t("The hotspot needs this PC to be online first"))?;
    if manager.TetheringOperationalState().map_err(text)? != TetheringOperationalState::On {
        let result = manager.StartTetheringAsync().and_then(|o| o.join()).map_err(text)?;
        let status = result.Status().map_err(text)?;
        if status != TetheringOperationStatus::Success {
            return Err(say!("The hotspot could not start (Windows status {})", status.0));
        }
        STARTED.store(true, Relaxed);
    }
    // Windows otherwise turns it off after some minutes without a device.
    if Manager::IsNoConnectionsTimeoutEnabled().unwrap_or(false)
        && Manager::DisableNoConnectionsTimeoutAsync().and_then(|o| o.join()).is_ok()
    {
        KEPT_AWAKE.store(true, Relaxed);
    }
    Ok(())
}

/// Undoes only what [`start`] changed.
pub fn stop() {
    if KEPT_AWAKE.swap(false, Relaxed) {
        let _ = Manager::EnableNoConnectionsTimeoutAsync().and_then(|o| o.join());
    }
    if STARTED.swap(false, Relaxed) {
        let _ = manager().and_then(|m| m.StopTetheringAsync()).and_then(|o| o.join());
    }
}

#[cfg(test)]
mod tests {
    /// Reads only: turning the hotspot off would drop connected devices.
    #[test]
    #[ignore]
    fn windows_tells_the_hotspot_state() {
        println!("hotspot on: {}", super::is_on().unwrap());
    }
}
