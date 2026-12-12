use calloop::{LoopHandle, futures::Scheduler};
use nmrs::NetworkManager;
use std::{rc::Rc, sync::Arc};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::UnboundedSender;
use tracing::warn;

use crate::{
    MasterEventLoop,
    vault::{
        bluetooth::{BluetoothAction, BluetoothEvent},
        notification::{DbusSignalEvent, NotificationAction},
        wifi::{
            WifiAction, WifiEvent, connect, disconnect, fetch_network_info, forget_network,
            initialise_network_manager, rescan_networks, wifi_toggle,
        },
    },
};

pub enum AsyncAction {
    InitialiseNetworkInstance,
    NetworkAction(WifiAction),
    BluetoothAction(BluetoothAction),
}

pub enum AsyncEvent {
    Ok,
    NetworkInitialised(Rc<NetworkManager>),
    NetworkAction(WifiEvent),
    BluetoothAction(BluetoothEvent),
}

pub(crate) struct ActionHandler {
    noti_tx: Option<UnboundedSender<DbusSignalEvent>>,
    scheduler: Option<Scheduler<Result<AsyncEvent, Box<dyn std::error::Error>>>>,
    pub(crate) network_manager: Option<Rc<NetworkManager>>,
    tokio_runtime: Option<Arc<Runtime>>,
    handle: LoopHandle<'static, MasterEventLoop>,
}

impl ActionHandler {
    pub(crate) fn new(
        noti_tx: Option<UnboundedSender<DbusSignalEvent>>,
        scheduler: Option<Scheduler<Result<AsyncEvent, Box<dyn std::error::Error>>>>,
        tokio_runtime: Option<Arc<Runtime>>,
        handle: LoopHandle<'static, MasterEventLoop>,
    ) -> Self {
        ActionHandler {
            noti_tx,
            scheduler,
            network_manager: None,
            tokio_runtime,
            handle,
        }
    }

    pub(crate) fn process_action(
        &mut self,
        action: Action,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match action {
            Action::NotificationMessage(msg) => match msg {
                NotificationAction::CallClose { id, reason } => {
                    if let Some(tx) = self.noti_tx.as_ref() {
                        if let Err(err) = tx.send(DbusSignalEvent::NotificationClosed {
                            id,
                            reason: reason as u32,
                        }) {
                            warn!("Error in closing notification: {err}");
                        }
                    } else {
                        warn!(
                            "Can't send close message if no active spell notification center running alongside"
                        );
                    }
                }
                NotificationAction::ActionInvoked { id, action_key } => {
                    if let Some(tx) = self.noti_tx.as_ref() {
                        if let Err(err) = tx.send(DbusSignalEvent::ActionInvoked { id, action_key })
                        {
                            warn!("Error in invoking action: {err}");
                        }
                    } else {
                        warn!(
                            "Can't send action message if no active spell notification center running alongside"
                        );
                    }
                }
            },
            Action::AsyncMessage(msg) => {
                let scheduler = if let Some(x) = self.scheduler.as_ref() {
                    x
                } else {
                    warn!("Can't perform these action as no wifi or network listeners present");
                    return Ok(());
                };
                match msg {
                    AsyncAction::InitialiseNetworkInstance => {
                        let Some(runtime) = self.tokio_runtime.clone() else {
                            warn!("Can't initialize NetworkManager without a Tokio runtime");
                            return Ok(());
                        };
                        scheduler
                            .schedule(initialise_network_manager(self.handle.clone(), runtime))?;
                    }
                    AsyncAction::NetworkAction(wifi_action) => {
                        let Some(nm) = self.network_manager.clone() else {
                            warn!(
                                "Can't perform network actions before NetworkManager is initialized"
                            );
                            return Ok(());
                        };
                        match wifi_action {
                            WifiAction::FetchNetworkInfo => {
                                scheduler.schedule(fetch_network_info(nm))?;
                            }
                            WifiAction::Connect { ssid, pass } => {
                                scheduler.schedule(connect(ssid, pass, nm))?;
                            }
                            WifiAction::Disconnect => {
                                scheduler.schedule(disconnect(nm))?;
                            }
                            WifiAction::WifiToggle(wifi_state) => {
                                scheduler.schedule(wifi_toggle(wifi_state, nm))?;
                            }
                            WifiAction::ForgetNetwork(ssid) => {
                                scheduler.schedule(forget_network(ssid, nm))?;
                            }
                            WifiAction::RescanNetwork => {
                                scheduler.schedule(rescan_networks(nm))?;
                            }
                        }
                    }
                    AsyncAction::BluetoothAction(_) => todo!(),
                }
            }
        }
        Ok(())
    }
}

pub enum Action {
    NotificationMessage(NotificationAction),
    AsyncMessage(AsyncAction),
}

impl From<NotificationAction> for Action {
    fn from(value: NotificationAction) -> Self {
        Action::NotificationMessage(value)
    }
}

impl From<AsyncAction> for Action {
    fn from(value: AsyncAction) -> Self {
        Action::AsyncMessage(value)
    }
}
