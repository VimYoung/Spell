#![doc(
    html_logo_url = "https://raw.githubusercontent.com/VimYoung/Spell/main/spell-framework/assets/spell_trans.png"
)]
#![doc(
    html_favicon_url = "https://raw.githubusercontent.com/VimYoung/Spell/main/spell-framework/assets/spell_trans.ico"
)]
#![doc = include_str!("../docs/entry.md")]
#![warn(missing_docs)]

mod actions;
mod configure;
#[cfg(docsrs)]
mod dummy_skia_docs;
mod event_macros;
#[cfg(feature = "i-slint-renderer-skia")]
#[cfg(not(docsrs))]
#[doc(hidden)]
mod skia_non_docs;
pub mod slint_adapter;
pub mod vault;
pub mod wayland_adapter;

pub use actions::{Action, AsyncAction, AsyncEvent};

/// It contains related enums and struct which are used to manage,
/// define and update various properties of a widget(viz a viz layer). You can import necessary
/// types from this module to implement relevant features. See docs of related objects for
/// their overview.
pub mod layer_properties {
    pub use crate::configure::{Dimension, WindowConf, WindowConfBuilder};
    pub mod internal {
        //! It is an internal trait required for the implementation of [`PopupSlint`](crate::PopupSlint)
        //!  .It is not to be used directly and contains internal types which are
        //! reluctantly exposed due to trait implementation. This module will probably
        //! be removed for a better alternative.
        pub use smithay_client_toolkit::{
            reexports::client::{QueueHandle, protocol::wl_surface::WlSurface},
            shell::xdg::popup::Popup,
        };
    }
    pub use smithay_client_toolkit::shell::wlr_layer::{
        Anchor as LayerAnchor, KeyboardInteractivity as BoardType, Layer as LayerType,
    };
    pub mod popup {
        //! This module holds all the related objects for creating and configuring
        //1 the XDG popup.
        pub use crate::configure::{PopupConf, PopupCore};
        pub use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_positioner::{
            Anchor as PopupAnchor,
            Gravity as PopupGravity
        };
    }
}
/// Components of this module are not be used by end user directly. This module contains
/// certain reexports used by public facing macros like [cast_spell] and [generate_widgets]
/// internally.
//
//  TODO: Macro internal needs to be scraped
pub mod macro_internal {
    pub use calloop::{Interest, Mode, PostAction, generic::Generic};
    pub use paste::paste;
    pub use tracing::{info, span::Span, warn};
}
use calloop::{
    EventLoop, LoopHandle, Mode, PostAction,
    futures::{self, Scheduler},
    generic::Generic,
};
use smithay_client_toolkit::{
    reexports::client::{QueueHandle, protocol::wl_surface::WlSurface},
    shell::xdg::popup::Popup,
};
use std::sync::Arc;
use std::{error::Error, os::fd::OwnedFd};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::UnboundedSender;
use tracing::{Level, span, trace, warn};

use crate::{
    actions::ActionHandler,
    configure::PopupCore,
    slint_adapter::SpellSkiaWinAdapter,
    vault::{
        Observer, Registry,
        ipc::set_ipc,
        notification::{DbusSignalEvent, set_notification},
        wifi::WifiEvent,
    },
    wayland_adapter::SpellWin,
};

/// This is an internal trait implemented by objects generated from [`generate_widgets`].
/// It helps in running every SpellWidget (like [SpellWin](`wayland_adapter::SpellWin`),
/// [SpellLock](`wayland_adapter::SpellLock`)) through the same event_loop function.
pub trait SpellAssociatedNew: std::fmt::Debug {
    /// Internal method used to call to update UI in a loop.
    fn on_call(&mut self) -> Result<(), Box<dyn Error>>;

    /// Internal method to receive handle
    fn get_fd_owned(&self) -> OwnedFd;

    /// Internal method used to retrive logging span of a window.
    fn get_span(&self) -> span::Span {
        span!(Level::INFO, "unnamed-widget")
    }

    // TODO: probably redundent in nature.
    /// Retrive the loophandle;
    fn get_handle(&self) -> Option<LoopHandle<'static, SpellWin>> {
        return None;
    }

    // TODO: Redundent in most cases, can be removed for something better.
    /// Internal method used to specify when to eliminate the event loop.
    fn is_locked(&self) -> bool {
        true
    }
}

/// Trait necessary to be implemented for an UI object to become a popup. It is
/// not the cleanest implementation and can be removed for a better/lighter alternative
/// or design pattern. To see an implementation, check the popup example from
/// spell-demo.
pub trait PopupSlint {
    /// Creates a new Instance of a slint frontend, wayland backend XDG popup.
    fn create_new(settings: PopupCore) -> Self
    where
        Self: Sized;

    /// Internal method not to be called directly.
    fn converter_popup(&self, wl_surface: &WlSurface, qh: &QueueHandle<SpellWin>);

    /// Internal method not to be called directly.
    fn inner(&self) -> &Popup;

    /// Internal method not to be called directly.
    fn first_configure(&self) -> bool;

    /// Internal method not to be called directly.
    fn adapter(&self) -> &std::rc::Rc<SpellSkiaWinAdapter>;
}

/// event loop function internally used by [`cast_spell`] for initiating screen locks.
/// Not to be used by end user.
pub fn cast_spell_lock<S: SpellAssociatedNew>(mut waywindow: S) -> Result<(), Box<dyn Error>> {
    let span = waywindow.get_span();
    let _gaurd = span.enter();
    trace!("{:?}", &waywindow);
    while waywindow.is_locked() {
        waywindow.on_call()?
    }
    Ok(())
}

struct MasterEventLoop {
    windows: Vec<SpellWin>,
    message_handler: ActionHandler,
    wifi_listeners:
        Vec<Box<dyn Observer<WifiEvent, ResultOutput = (), ErrorOutput = Box<dyn Error>>>>,
}

impl MasterEventLoop {
    fn new(
        windows: Vec<SpellWin>,
        noti_tx: Option<UnboundedSender<DbusSignalEvent>>,
        scheduler: Option<Scheduler<Result<AsyncEvent, Box<dyn std::error::Error>>>>,
        wifi_listeners: Vec<
            Box<dyn Observer<WifiEvent, ResultOutput = (), ErrorOutput = Box<dyn Error>>>,
        >,
        tokio_runtime: Option<Arc<Runtime>>,
        handle: LoopHandle<'static, MasterEventLoop>,
    ) -> Self {
        MasterEventLoop {
            windows,
            message_handler: ActionHandler::new(noti_tx, scheduler, tokio_runtime, handle),
            wifi_listeners,
        }
    }
}

/// event loop function internally used by [`cast_spell`] for multiple widget setups.
/// Not to be used by end user.
pub fn cast_spells_new(
    mut windows: Vec<SpellWin>,
    registry: Option<Registry>,
) -> Result<(), Box<dyn std::error::Error>> {
    let Registry {
        ipc_listeners,
        wifi_listeners,
        notification_center,
    } = registry.unwrap_or_default();

    let mut event_loop = EventLoop::try_new().unwrap();
    let handle = event_loop.handle();

    // Setting Concerned IPC handles.
    set_ipc(&mut windows, ipc_listeners)?;

    // Setting Notification
    let mut noti_tx = None;
    if let Some((notification_widget_name, ui_noti)) = notification_center {
        if let Some(index) = windows
            .iter()
            .position(|x| x.layer_name == notification_widget_name)
        {
            noti_tx = Some(set_notification(&windows[index], ui_noti)?);
        } else {
            warn!("Notification can't be set as given layer name widget is not given in windows");
        }
    }

    // Setting EventListener for wifi and bluetooth observers
    let mut sx = None;
    let mut tokio_runtime = None;
    if !wifi_listeners.is_empty() {
        tokio_runtime = Some(Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?,
        ));
        let (executor, scheduler) =
            futures::executor::<Result<AsyncEvent, Box<dyn std::error::Error>>>().unwrap();
        sx = Some(scheduler);
        handle.insert_source(
            executor,
            |result, _, data: &mut MasterEventLoop| match result {
                Ok(event) => match event {
                    AsyncEvent::Ok => {}
                    AsyncEvent::NetworkInitialised(network_manager) => {
                        data.message_handler.network_manager = Some(network_manager);
                    }
                    AsyncEvent::NetworkAction(wifi_event) => {
                        for observer in data.wifi_listeners.iter() {
                            // TODO: handle the error gracefully
                            let _ = observer.process_message(wifi_event.clone());
                        }
                    }
                    AsyncEvent::BluetoothAction(_) => todo!(),
                },
                Err(err) => {
                    eprintln!("Received error when executing future: {}", err);
                }
            },
        )?;
        windows[0].perform_action(AsyncAction::InitialiseNetworkInstance.into());
    }

    if !wifi_listeners.is_empty() {
        // handle.insert_source(StreamSource::new(stream), callback)
    }

    // Setting the UI eventloop calls in the master event loop.
    for (id, win) in windows.iter().enumerate() {
        let inner_handle = win.get_fd_owned();
        let span = win.get_span().clone();
        let _ = handle.insert_source(
            Generic::new(inner_handle, calloop::Interest::READ, Mode::Level),
            move |_, _, shared_data: &mut MasterEventLoop| {
                span.in_scope(|| {
                    if let Err(error) = shared_data.windows[id].on_call() {
                        warn!("Error executing dispatch: {}", error);
                    };
                });

                // Flushing action messages.
                for message in shared_data.windows[id].actions.drain(..) {
                    // TODO: handle the error gracefully
                    let _ = shared_data.message_handler.process_action(message);
                }
                Ok(PostAction::Continue)
            },
        );
    }

    // Dispatch each window once before entering the event loop
    for win in windows.iter_mut() {
        let span = win.get_span();
        let _guard = span.enter();

        if let Err(error) = win.on_call() {
            warn!("Error executing initial dispatch: {}", error);
        }
    }

    let mut master_event_loop = MasterEventLoop::new(
        windows,
        noti_tx,
        sx,
        wifi_listeners,
        tokio_runtime,
        event_loop.handle().clone(),
    );
    event_loop.run(None, &mut master_event_loop, |_| {})?;
    Ok(())
}

// TODO: Update the cast spell documentation to remove IpcControler and mention
// the new registry API.
//
// TODO: Various functions can be sufficed with pub(super) and not pub(crate), reevaluate every
// function.
// TODO: make the converter back to non mut reference if possible.
// TODO: Update docs of spellock and spellwin to justify their use being purely internal.
// TODO: update the blog with latest API changes in spell-framework.
// TODO: update the constant vals so that the new APIs are used.
// TODO: and configuration file to ensure that a single widget is open for a single layer name.
// TODO: IMPORTANT LOGGING SUBSCRIBER LOGIC NEEDS TO BE UNIFIED AND NOT WINDOW SPECIFIC.
// TODO: it is necessary to call join unwrap on spawned threads to ensure
// that they are closed when main thread closes.
// TODO: linux's DNF Buffers needs to be used to improve rendering and avoid conversions
// from CPU to GPU and vice versa.
// TO REMEMBER I removed dirty region from spellskiawinadapter but it can be added
// if I want to make use of the dirty region information to strengthen my rendering.
// TODO: lock screen behaviour in a multi-monitor setup needs to be tested.
// Provide a method in the macro to disable tracing_subsriber completely for some project
// which want's to do it themselves.
// cast spell macro should be having following values.
// 1. Disable log: should disable setting subscriber, generally for the project to use or for
// someone to set their own.
