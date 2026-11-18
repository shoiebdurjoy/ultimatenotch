//! Whether the PC reaches the internet, and a call each time Windows says
//! the network changed (no polling).

use windows::Networking::Connectivity::{
    NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler,
};

/// True when Windows reports internet access (not merely a local network).
pub fn internet_online() -> bool {
    NetworkInformation::GetInternetConnectionProfile()
        .and_then(|profile| profile.GetNetworkConnectivityLevel())
        .is_ok_and(|level| level == NetworkConnectivityLevel::InternetAccess)
}

/// Calls `changed` on Windows' thread pool whenever the network status
/// changes. The subscription lasts as long as the app.
pub fn start_network_watch(changed: impl Fn() + Send + Sync + 'static) {
    let handler = NetworkStatusChangedEventHandler::new(move |_| {
        changed();
        Ok(())
    });
    if let Err(e) = NetworkInformation::NetworkStatusChanged(&handler) {
        log::warn!("could not watch the network: {e}");
    }
}
