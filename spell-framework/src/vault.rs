//! `vault` contains the necessary utilities/APTs for various common tasks required
//! when creating a custom shell. Here, "server" refers to spell backend and "client"
//! refers to user of this crate.
//!
//! <div class="warning">
//! For now, this module doesn't contain much utilities. As, more common methods
//! are added, docs will expand to include examples and panic cases.
//! </div>
//!
//! The vault has an [`Observer`] trait, the basic workflow for almost every
//! interface is that each sub module of vault contains an `*Action` and `*Event`
//! enum. This is to enable communicaiton between server and client.
//!
//! 1. **Server to client** : This communication happens through [`Observer`] trait
//! implementation. It is to be implemented by slint's generated widgets and then
//! be registered in the registry based on the requriement. registering an observer
//! often involves type casting it to appropriate casted dyn Observer implemntation
//! required by the registry.
//! 2. **Client to server** : This communication happens through [`perform_action`](`crate::wayland_adapter::SpellWin::perform_action`)
//! method of `SpellWin` and it's `WinHandle`. It is important to note that the
//! action is only processed if there exists an active observer for that service
//! in the current scope. It is because the spell backend is lazy and only initialise
//! certain event listeners when there exists an observer.
//!
//! This sort of architecture is fruitful in various ways. For example for an audio
//! based interface (coming soon), the widget can change the volume by calling
//! an action but can also update it's own state when volume is updated by other
//! applicaitons or means. This prevents frequent poll events and potential CPU
//! cycle burns for trivial tasks. Explicit subscription base model let you swap
//! a spell service with custom code if you want so.
use crate::vault::{
    application::desktop_entry_extracter,
    ipc::IpcEvent,
    notification::{NotiError, NotifyEvent},
    wifi::WifiEvent,
};
pub use mpris;
pub use rust_fuzzy_search::fuzzy_search_best_n;
use std::{
    collections::HashMap,
    env,
    error::Error,
    ffi::OsStr,
    path::{Component, Path, PathBuf},
};

pub mod application;
pub mod bluetooth;
pub mod ipc;
pub mod notification;
pub mod wifi;

/// This trait implementation is used by vault modules to listen to events from
/// the client
pub trait Observer<A> {
    /// Return value type of the Observer
    type ResultOutput;
    /// Return Error type of the Observer
    type ErrorOutput;

    /// Process incoming messages from the server, this function is called by spell
    /// backend to fire the latest events.
    fn process_message(&self, event: A) -> Result<Self::ResultOutput, Self::ErrorOutput>;
}

/// Registry is the struct which stores all the listeners for a particular service
/// defined in `vault`. It is used to manually subscriber as a listener after
/// implementing the concerned [`Observer`] trait variant.
#[derive(Default)]
pub struct Registry {
    pub(crate) ipc_listeners: HashMap<
        String,
        Box<dyn Observer<IpcEvent, ResultOutput = String, ErrorOutput = Box<dyn Error>>>,
    >,
    pub(crate) wifi_listeners:
        Vec<Box<dyn Observer<WifiEvent, ResultOutput = (), ErrorOutput = Box<dyn Error>>>>,
    pub(crate) notification_center: Option<(
        String,
        Box<dyn Observer<NotifyEvent, ResultOutput = (), ErrorOutput = NotiError>>,
    )>,
}

impl Registry {
    /// Used to add widgets which have an active IPC event observer implementation.
    pub fn add_ipc_listener(
        &mut self,
        name: String,
        listener: Box<dyn Observer<IpcEvent, ResultOutput = String, ErrorOutput = Box<dyn Error>>>,
    ) {
        self.ipc_listeners.insert(name, listener);
    }

    /// Used to add widgets which have an active Notification event observer implementation.
    pub fn add_noti(
        &mut self,
        name: String,
        nc: Box<dyn Observer<NotifyEvent, ResultOutput = (), ErrorOutput = NotiError>>,
    ) {
        self.notification_center = Some((name, nc));
    }

    /// Used to add wifi observers.
    pub fn add_wifi_listener(
        &mut self,
        nm: Box<dyn Observer<WifiEvent, ResultOutput = (), ErrorOutput = Box<dyn Error>>>,
    ) {
        self.wifi_listeners.push(nm);
    }
}

/// AppSelector stores the data for each application with possible actions. Known bugs
/// include failing to open flatpak apps in certain cases and failing to find icons
/// of apps in certain cases both of which will be fixed in coming releases.
#[derive(Debug, Clone)]
pub struct AppSelector {
    /// Storing [`AppData`] in a vector.
    pub app_list: Vec<AppData>,
}

impl Default for AppSelector {
    fn default() -> Self {
        let data_dirs: String =
            env::var("XDG_DATA_DIRS").expect("XDG_DATA_DIRS couldn't be fetched");
        let mut app_line_data: Vec<AppData> = Vec::new();
        let mut data_dirs_vec = data_dirs.split(':').collect::<Vec<_>>();
        // Adding some other directories.
        data_dirs_vec.push("/home/ramayen/.local/share/");
        for dir in data_dirs_vec.iter() {
            // To check if the directory mentioned in var actually exists.
            if Path::new(dir).is_dir() {
                for inner_dir in Path::new(dir)
                    .read_dir()
                    .expect("Couldn't read the directory")
                    .flatten()
                {
                    // if let Ok(inner_dir_present) = inner_dir {
                    if *inner_dir
                        .path()
                        .components()
                        .collect::<Vec<_>>()
                        .last()
                        .unwrap()
                        == Component::Normal(OsStr::new("applications"))
                    {
                        let app_dir: PathBuf = inner_dir.path();
                        for entry_or_dir in
                            app_dir.read_dir().expect("Couldn't read app dir").flatten()
                        {
                            if entry_or_dir.path().is_dir() {
                                println!("Encountered a directory");
                            } else if entry_or_dir.path().extension() == Some(OsStr::new("desktop"))
                            {
                                let new_data: Vec<Option<AppData>> =
                                    desktop_entry_extracter(entry_or_dir.path());
                                let filtered_data: Vec<AppData> = new_data
                                    .iter()
                                    .filter_map(|val| val.to_owned())
                                    .filter(|new| {
                                        !app_line_data.iter().any(|existing| {
                                            existing.desktop_file_id == new.desktop_file_id
                                        })
                                    })
                                    .collect();
                                app_line_data.extend(filtered_data);
                            } else if entry_or_dir.path().is_symlink() {
                                println!("GOt the symlink");
                            } else {
                                // println!("Found something else");
                            }
                        }
                    }
                }
            }
        }

        AppSelector {
            app_list: app_line_data,
        }
    }
}

impl AppSelector {
    /// Returns an iterator over primary enteries of applications.
    pub fn get_primary(&self) -> impl Iterator<Item = &AppData> {
        self.app_list.iter().filter(|val| val.is_primary)
    }

    /// Returns an iterator of all enteries of all applications.
    pub fn get_all(&self) -> impl Iterator<Item = &AppData> {
        self.app_list.iter()
    }

    /// Returns an iterator over the most relevent result of applications' primary enteries
    /// for a given string query. `size` determines the number of enteries to
    /// yield.
    pub fn query_primary(&self, query_val: &str, size: usize) -> Vec<&AppData> {
        let query_val = query_val.to_lowercase();
        let query_list = self
            .app_list
            .iter()
            .filter(|val| val.is_primary)
            .map(|val| val.name.to_lowercase())
            .collect::<Vec<String>>();
        let query_list: Vec<&str> = query_list.iter().map(|v| v.as_str()).collect();
        let best_match_names: Vec<&str> =
            fuzzy_search_best_n(query_val.as_str(), &query_list, size)
                .iter()
                .map(|val| val.0)
                .collect();
        best_match_names
            .iter()
            .map(|app_name| {
                self.app_list
                    .iter()
                    .find(|val| val.name.to_lowercase().as_str() == *app_name)
                    .unwrap()
            })
            .collect::<Vec<&AppData>>()
    }

    /// Returns an iterator over the most relevent result of all applications' enteries
    /// for a given string query. `size` determines the number of enteries to
    /// yield.
    pub fn query_all(&self, query_val: &str, size: usize) -> Vec<&AppData> {
        let query_val = query_val.to_lowercase();
        let query_list = self
            .app_list
            .iter()
            .map(|val| val.name.to_lowercase())
            .collect::<Vec<String>>();
        let query_list: Vec<&str> = query_list.iter().map(|v| v.as_ref()).collect();
        let best_match_names: Vec<&str> =
            fuzzy_search_best_n(query_val.as_str(), &query_list, size)
                .iter()
                .map(|val| val.0)
                .collect();

        best_match_names
            .iter()
            .map(|app_name| {
                self.app_list
                    .iter()
                    .find(|val| val.name.to_lowercase().as_str() == *app_name)
                    .unwrap()
            })
            .collect::<Vec<&AppData>>()
    }
}

// TODO add representation for GenericName and comments for better searching
/// Stores the relevent data for an application. Used internally by [`AppSelector`].
#[derive(Debug, Clone)]
pub struct AppData {
    /// Unique ID of an application desktop file according to
    /// [spec](https://specifications.freedesktop.org/desktop-entry-spec/latest/file-naming.html#desktop-file-id).
    pub desktop_file_id: String,
    /// Determines if the entry is primary or an action of an application.
    pub is_primary: bool,
    /// Image path of the application if could be fetched.
    pub image_path: Option<String>,
    /// Name of application
    pub name: String,
    /// Execute command which runs in an spaned thread when an application is asked to run.
    pub exec_comm: Option<String>,
}

// TODO have to replace fuzzy search with a custom implementation to avoid dependency.
// There needs to be performance improvements in AppSelector's default implementation
// TODO add an example section in this module with pseudocode for trait implementations.
