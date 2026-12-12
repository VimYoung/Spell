//! Notification related objects like actions, events and structs.
use crate::{vault::Observer, wayland_adapter::SpellWin};
use calloop::channel::{self, Sender};
use std::{cmp::Ordering, collections::HashMap};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};
use zbus::{Variant, fdo::Error as BusError, interface, object_server::SignalEmitter};

pub enum NotifyEvent {
    Noti(Notification),
    NotificationClosed(u32),
}

/// Error type used by [`NotificationManager`].
#[derive(Debug)]
pub enum NotiError {
    /// Returned when a new notification can't be handled by the custom implementation.
    MessageUnprocessed,
    /// Returned when a message close request has been failed and the notification
    /// is not closed.
    MessageCloseFailed,
}

pub enum NotificationAction {
    CallClose { id: u32, reason: CloseReason },
    ActionInvoked { id: u32, action_key: String },
}

pub(crate) fn set_notification(
    win: &SpellWin,
    ui: Box<dyn Observer<NotifyEvent, ResultOutput = (), ErrorOutput = NotiError>>,
) -> Result<UnboundedSender<DbusSignalEvent>, Box<dyn std::error::Error>> {
    let (sender, rx) = channel::channel::<NotifyEvent>();
    let (tx, dbus_rx) = tokio::sync::mpsc::unbounded_channel::<DbusSignalEvent>();

    let layer_name = win.layer_name.clone();
    let sender_cl = sender.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            //TODO handle and report the error here
            let _ = notification_service_enter(sender_cl, layer_name, dbus_rx).await;
        });
    });

    win.get_handler()
        .0
        .insert_source(rx, move |event, _, _| match event {
            channel::Event::Msg(msg) => {
                if let Err(err) = ui.process_message(msg) {
                    warn!("Error processing notification event: {err:?}");
                }
            }
            channel::Event::Closed => info!("Notification Channel to async thread is closed!"),
        })?;
    Ok(tx)
}

async fn notification_service_enter(
    sender: Sender<NotifyEvent>,
    layer_name: String,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<DbusSignalEvent>,
) -> zbus::fdo::Result<()> {
    let conn = zbus::Connection::session().await?;
    conn.object_server()
        .at(
            "/org/freedesktop/Notifications",
            NotificationHandler {
                sender: sender.clone(),
                layer_name,
                next_id: 1,
                notifications: Vec::new(),
            },
        )
        .await?;
    info!("Object server is setup");
    if let Err(err) = conn.request_name("org.freedesktop.Notifications").await {
        warn!("Error When creating notification crate {:?}", err);
    }
    info!("Notification service is live with the provided name");

    while let Some(event) = rx.recv().await {
        if let Ok(iface_ref) = conn
            .object_server()
            .interface::<_, NotificationHandler>("/org/freedesktop/Notifications")
            .await
        {
            let emitter = iface_ref.signal_emitter();
            match event {
                DbusSignalEvent::ActionInvoked { id, action_key } => {
                    let _ = NotificationHandler::action_invoked(emitter, id, &action_key).await;
                }
                DbusSignalEvent::NotificationClosed { id, reason } => {
                    let _ = NotificationHandler::notification_closed(emitter, id, reason).await;
                }
            }
        }
    }

    Ok(())
}

/// Event enum used to route notification signals back to the primary dbus thread.
pub(crate) enum DbusSignalEvent {
    /// Sent when an action is triggered.
    ActionInvoked {
        /// The id of the notification.
        id: u32,
        /// The specific action key associated with the specyfic action,
        action_key: String,
    },
    /// Sent when a notification is closed.
    NotificationClosed {
        /// The id of the notification.
        id: u32,
        /// The reason for the notification being closed.
        reason: u32,
    },
}

/// Reason to close a notification in [`NOTIFICATION_EVENT`].
#[derive(Debug)]
pub enum CloseReason {
    /// The notification expired
    Expired = 1,
    /// The notification was dismissed by the user
    Dismissed = 2,
    /// The notification was closed by a call to CloseNotification Server method.
    ByCall = 3,
    /// Undefined/reserved reasons
    Undefined = 4,
}

/// Object representing a notification.
#[derive(Debug, Clone)]
pub struct Notification {
    /// id of the notification.
    pub id: u32,
    /// Name of app invoking the notification.
    pub appname: String,
    /// Summary (generally main title) of the notification.
    pub summary: String,
    /// Optionaly sub-title of the notification.
    pub subtitle: Option<String>,
    /// Body of the notificaiton.
    pub body: String,
    /// Icon path of the notification.
    pub icon: String,
    /// Hints of the notification. Refer [here](https://specifications.freedesktop.org/notification/1.3/hints.html)
    ///  for more details.
    pub hints: Vec<Hint>,
    /// Specified actions by the notification. Currently partially implemented.
    pub actions: Vec<String>,
    /// Specified timeout in which the notification expects to expire itself.
    pub timeout: Timeout,
}

/// Hints provided by a notification. Refer [here](https://specifications.freedesktop.org/notification/1.3/hints.html)
/// for more details. Currently "image-data" and "image_data" hints are not supported.
#[derive(Debug, Clone)]
pub enum Hint {
    /// When set, a server that has the "action-icons" capability will attempt to
    /// interpret any action identifier as a named icon. The localized display name
    ///  will be used to annotate the icon for accessibility purposes. The icon name
    ///  should be compliant with the Freedesktop.org Icon Naming Specification.
    ActionIcons(bool),
    /// The type of notification this is.
    Category(String),
    /// This specifies the name of the desktop filename representing the  calling
    /// program. This should be the same as the prefix used for the application's
    /// .desktop file. An example would be "rhythmbox" from "rhythmbox.desktop".
    ///  This can be used by the daemon to retrieve the correct icon for the application,
    ///  for logging purposes, etc.
    DesktopEntry(String),
    /// Alternative way to define the notification image. See [Icons and Images](https://specifications.freedesktop.org/notification/1.3/icons-and-images.html).
    ImagePath(String),
    /// When set the server will not automatically remove the notification when
    ///  an action has been invoked. The notification will remain resident in the
    ///  server until it is explicitly removed by the user or by the sender. This
    ///  hint is likely only useful when the server has the "persistence" capability.
    Resident(bool),
    /// The path to a sound file to play when the notification pops up.
    SoundFile(String),
    /// A themeable named sound from the freedesktop.org [sound naming specification](https://0pointer.de/public/sound-naming-spec.html)
    /// to play when the notification pops up. Similar to icon-name, only for sounds. An example would be "message-new-instant".
    SoundName(String),
    /// Causes the server to suppress playing any sounds, if it has that ability.
    /// This is usually set when the client itself is going to play its own sound.
    SuppressSound(bool),
    /// When set the server will treat the notification as transient and by-pass
    ///  the server's persistence capability, if it should exist.
    Transient(bool),
    /// Specifies the X location on the screen that the notification should point to. The "y" hint must also be specified.
    X(i32),
    /// Specifies the Y location on the screen that the notification should point to. The "x" hint must also be specified.
    Y(i32),
    /// The urgency level.
    Urgency(Urgency),
    // Custom(String, String),
    // CustomInt(String, i32),
    /// Invalid hint passed and not processed.
    Invalid,
}

/// The proposed urgency level by the notification, implementations of trait [`NotificationManager`]
/// can mark the accent color of their notifications based on this.
#[derive(Debug, Clone)]
pub enum Urgency {
    /// The urgency of the notification is low. Like completion of some unimportant task
    /// by some application.
    Low = 0,
    /// The urgency of the notification is normal. Used by most notifications.
    Normal = 1,
    /// The urgency of the notification is critical. This urgency level is used by
    /// low battery, shutdown related etc notification types.
    Critical = 2,
}

/// Timeout duration for a notification.
#[derive(Debug, Clone)]
pub enum Timeout {
    /// Use server's default duration to close a notification.
    Default,
    /// Don't close the notification until closed by the end user.
    Never,
    /// Close the notification after specified milliseconds.
    Milliseconds(i32),
}

struct NotificationHandler {
    sender: Sender<NotifyEvent>,
    layer_name: String,
    next_id: u32,
    notifications: Vec<Notification>,
}

#[interface(name = "org.freedesktop.Notifications")]
impl NotificationHandler {
    async fn get_capabilities(&self) -> Result<Vec<String>, BusError> {
        info!("capabilities called");
        // body-markup will be implemented in the future maybe. icon-multi is not
        // added since slint doen't yet support animated images.
        Ok([
            "actions",
            "body",
            "body-images",
            "icon-static",
            "persistence",
        ]
        .iter()
        .map(|x| x.to_string())
        .collect())
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &mut self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, zbus::zvariant::Variant<'_>>,
        expire_timeout: i32,
    ) -> Result<u32, BusError> {
        info!("Notifcation event received");
        let id = if replaces_id == 0 {
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1);
            if self.next_id == 0 {
                self.next_id = 1;
            }
            id
        } else {
            replaces_id
        };
        let notification = Notification {
            id,
            appname: app_name,
            summary,
            subtitle: None,
            body,
            icon: app_icon,
            hints: hints
                .into_iter()
                .map(|(key, value)| {
                    let val: Hint = match key.as_str() {
                        "action-icons" => {
                            if let Variant::Bool(x) = value {
                                Hint::ActionIcons(x)
                            } else {
                                Hint::Invalid
                            }
                        }
                        "category" => {
                            if let Variant::Str(x) = value {
                                Hint::Category(x.to_string())
                            } else {
                                Hint::Invalid
                            }
                        }
                        "desktop-entry" => {
                            if let Variant::Str(x) = value {
                                Hint::DesktopEntry(x.to_string())
                            } else {
                                Hint::Invalid
                            }
                        }
                        "image-data" => Hint::Invalid,
                        "image_data" => Hint::Invalid,
                        "image-path" => {
                            if let Variant::Str(x) = value {
                                Hint::ImagePath(x.to_string())
                            } else {
                                Hint::Invalid
                            }
                        }
                        "image_path" => {
                            if let Variant::Str(x) = value {
                                Hint::ImagePath(x.to_string())
                            } else {
                                Hint::Invalid
                            }
                        }
                        "icon_data" => Hint::Invalid,
                        "resident" => {
                            if let Variant::Bool(x) = value {
                                Hint::Resident(x)
                            } else {
                                Hint::Invalid
                            }
                        }
                        "sound-file" => {
                            if let Variant::Str(x) = value {
                                Hint::SoundFile(x.to_string())
                            } else {
                                Hint::Invalid
                            }
                        }
                        "sound-name" => {
                            if let Variant::Str(x) = value {
                                Hint::SoundName(x.to_string())
                            } else {
                                Hint::Invalid
                            }
                        }
                        "suppress-sound" => {
                            if let Variant::Bool(x) = value {
                                Hint::SuppressSound(x)
                            } else {
                                Hint::Invalid
                            }
                        }
                        "transient" => {
                            if let Variant::Bool(x) = value {
                                Hint::Transient(x)
                            } else {
                                Hint::Invalid
                            }
                        }
                        "x" => {
                            if let Variant::I32(x) = value {
                                Hint::X(x)
                            } else {
                                Hint::Invalid
                            }
                        }
                        "y" => {
                            if let Variant::I32(x) = value {
                                Hint::Y(x)
                            } else {
                                Hint::Invalid
                            }
                        }
                        "urgency" => {
                            if let Variant::U8(x) = value {
                                Hint::Urgency(match x {
                                    0 => Urgency::Low,
                                    1 => Urgency::Normal,
                                    2 => Urgency::Critical,
                                    _ => Urgency::Normal,
                                })
                            } else {
                                Hint::Invalid
                            }
                        }
                        err => {
                            warn!("Invalid hint passed with key: {}", err);
                            Hint::Invalid
                        }
                    };
                    val
                })
                .collect(),
            actions,
            timeout: match expire_timeout.cmp(&0) {
                Ordering::Equal => Timeout::Never,
                Ordering::Greater => Timeout::Milliseconds(expire_timeout),
                Ordering::Less => Timeout::Default,
            },
        };
        let _ = self
            .sender
            .clone()
            .send(NotifyEvent::Noti(notification.clone()));
        self.notifications.push(notification);
        Ok(id)
    }

    async fn close_notification(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        id: u32,
    ) -> Result<(), BusError> {
        emitter.notification_closed(id, 4).await?;
        if let Err(err) = self
            .sender
            .clone()
            .send(NotifyEvent::NotificationClosed(id))
        {
            warn!("Error calling CloseNotification: {err}")
        }
        Ok(())
    }

    async fn get_server_information(&self) -> Result<(String, String, String, String), BusError> {
        Ok((
            "SpellNC-".to_string() + self.layer_name.as_str(),
            "VimYoung".to_string(),
            "0.0.1".to_string(),
            "1.3".to_string(),
        ))
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;
}
