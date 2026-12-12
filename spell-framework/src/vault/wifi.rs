use calloop::{LoopHandle, stream::StreamSource};
use nmrs::{NetworkManager, SettingsChange, WifiSecurity};
use std::rc::Rc;
use tracing::{info, warn};

use crate::{MasterEventLoop, actions::AsyncEvent};

#[derive(Clone)]
pub enum WifiEvent {
    Networks(Vec<WifiData>, i32),
    AccessPointsChanged,
    DeviceChanged { interface: Option<String> },
    ActiveConnectionsChanged,
    WirelessEnabledChanged,
    SettingsChanged(SettingsChange),
    ConnectivityChanged,
    NetworkManagerRestarted,
    Unknown,
}

#[derive(Clone)]
pub struct WifiData {
    pub connection_status: ConnectionStatus,
    pub name: String,
    pub pass_error: bool,
    pub strength: f32,
}

#[derive(Clone)]
pub enum ConnectionStatus {
    Connected,
    Known,
    Unknown,
}

pub enum WifiAction {
    FetchNetworkInfo,
    Connect { ssid: String, pass: String },
    Disconnect,
    WifiToggle(bool),
    ForgetNetwork(String),
    RescanNetwork,
}

pub(crate) async fn initialise_network_manager(
    handle: LoopHandle<'static, MasterEventLoop>,
) -> Result<AsyncEvent, Box<dyn std::error::Error>> {
    let nm = NetworkManager::new().await?;
    let source = StreamSource::new(nm.network_events().await?)?;
    let _ = handle.insert_source(source, |event, _, data| {
        if let Some(network_event) = event {
            match network_event {
                Ok(msg) => {
                    let wifi_event = match msg {
                        nmrs::NetworkEvent::AccessPointsChanged => WifiEvent::AccessPointsChanged,
                        nmrs::NetworkEvent::DeviceChanged { interface } => {
                            WifiEvent::DeviceChanged { interface }
                        }
                        nmrs::NetworkEvent::ActiveConnectionsChanged => {
                            WifiEvent::ActiveConnectionsChanged
                        }
                        nmrs::NetworkEvent::WirelessEnabledChanged => {
                            WifiEvent::WirelessEnabledChanged
                        }
                        nmrs::NetworkEvent::SettingsChanged(settings_change) => {
                            WifiEvent::SettingsChanged(settings_change)
                        }
                        nmrs::NetworkEvent::ConnectivityChanged => WifiEvent::ConnectivityChanged,
                        nmrs::NetworkEvent::NetworkManagerRestarted => {
                            WifiEvent::NetworkManagerRestarted
                        }
                        _ => {
                            info!("Unprocessed message commint from network events");
                            WifiEvent::Unknown
                        }
                    };
                    for observer in data.wifi_listeners.iter() {
                        observer.process_message(wifi_event.clone());
                    }
                }
                Err(_) => warn!("Message disrupted due to ConnectionError"),
            }
        }
    });
    Ok(AsyncEvent::NetworkInitialised(Rc::new(nm)))
}

pub(crate) async fn fetch_network_info(
    nm: Rc<NetworkManager>,
) -> Result<AsyncEvent, Box<dyn std::error::Error>> {
    let mut networks = nm.list_networks(None).await?;
    networks.sort_by_key(|key| key.ssid.clone());
    let connected_network = networks
        .iter()
        .position(|network| network.is_active)
        .map(|x| x as i32)
        .unwrap_or(-1);

    // // FIXME:: No way to manage and display if ethernet is in use.
    let wifi_lines: Vec<WifiData> = networks
        .iter()
        .map(|network| {
            let connection_status = if network.is_active {
                ConnectionStatus::Connected
            } else if network.known {
                ConnectionStatus::Known
            } else {
                ConnectionStatus::Unknown
            };
            WifiData {
                connection_status,
                name: String::from(network.ssid.clone()),
                pass_error: false,
                strength: network.strength.unwrap_or_default() as f32,
            }
        })
        .collect();
    Ok(AsyncEvent::NetworkAction(WifiEvent::Networks(
        wifi_lines,
        connected_network,
    )))
}

pub(crate) async fn connect(
    ssid: String,
    pass: String,
    nm: Rc<NetworkManager>,
) -> Result<AsyncEvent, Box<dyn std::error::Error>> {
    nm.connect(
        ssid.as_str(),
        None,
        WifiSecurity::WpaPsk {
            psk: pass.as_str().into(),
        },
    )
    .await?;
    Ok(AsyncEvent::Ok)
}

pub(crate) async fn disconnect(
    nm: Rc<NetworkManager>,
) -> Result<AsyncEvent, Box<dyn std::error::Error>> {
    nm.disconnect(None).await?;
    Ok(AsyncEvent::Ok)
}

pub(crate) async fn wifi_toggle(
    wifi_on: bool,
    nm: Rc<NetworkManager>,
) -> Result<AsyncEvent, Box<dyn std::error::Error>> {
    nm.set_wireless_enabled(wifi_on).await?;
    Ok(AsyncEvent::Ok)
}

pub(crate) async fn forget_network(
    ssid: String,
    nm: Rc<NetworkManager>,
) -> Result<AsyncEvent, Box<dyn std::error::Error>> {
    nm.forget(ssid.as_str()).await?;
    Ok(AsyncEvent::Ok)
}

pub(crate) async fn rescan_networks(
    nm: Rc<NetworkManager>,
) -> Result<AsyncEvent, Box<dyn std::error::Error>> {
    nm.scan_networks(None).await?;
    fetch_network_info(nm).await
}
