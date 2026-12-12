//! Module containing Ipc Event implementation.
use std::{collections::HashMap, error::Error, io::Write};

use calloop::{Interest, Mode, PostAction::Continue, generic::Generic};
use tracing::warn;

use crate::{vault::Observer, wayland_adapter::SpellWin};

pub enum IpcEvent {
    GetType { key: String },
    ChangeVal { key: String, val: String },
    CustomCommand { command: String },
}

pub(crate) fn set_ipc(
    windows: &mut Vec<SpellWin>,
    mut ipc_listeners: HashMap<
        String,
        Box<dyn Observer<IpcEvent, ResultOutput = String, ErrorOutput = Box<dyn Error>>>,
    >,
) -> Result<(), Box<dyn Error>> {
    // Setting the IPC capabilities
    for win in windows.iter_mut() {
        let ui_ipc = if ipc_listeners.contains_key(win.layer_name.as_str()) {
            ipc_listeners.remove(win.layer_name.as_str())
        } else {
            None
        };

        let socket_path = format!("/tmp/{}_ipc.sock", win.layer_name);
        let _ = std::fs::remove_file(&socket_path);

        let listener = std::os::unix::net::UnixListener::bind(&socket_path)?;
        let listener_clone = listener.try_clone().unwrap();

        listener.set_nonblocking(true)?;
        win.ipc_listener = Some(listener_clone);

        let _ = win.get_handler().0.insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            move |_, _, data| {
                loop {
                    match data.ipc_listener.as_ref().unwrap().accept() {
                        Ok((mut stream, _addr)) => {
                            let mut request = String::new();

                            if let Err(_) = std::io::Read::read_to_string(&mut stream, &mut request)
                            {
                                warn!("Couldn't read CLI stream");
                            }

                            let (operation, command_args) =
                                request.split_once(" ").unwrap_or((request.trim(), ""));
                            let (command, args) = command_args
                                .split_once(" ")
                                .unwrap_or((command_args.trim(), ""));

                            match operation {
                                "hide" => data.hide(),
                                "show" => data.show_again(),
                                _ => {
                                    if let Some(ui_ipc) = ui_ipc.as_ref() {
                                        match operation {
                                            "update" => {
                                                let _ =
                                                    ui_ipc.process_message(IpcEvent::ChangeVal {
                                                        key: command.to_string(),
                                                        val: args.to_string(),
                                                    });
                                            }
                                            "look" => {
                                                if let Ok(return_value) =
                                                    ui_ipc.process_message(IpcEvent::GetType {
                                                        key: command.to_string(),
                                                    })
                                                    && let Err(_) =
                                                        stream.write_all(return_value.as_bytes())
                                                {
                                                    warn!("Couldn't send back return type");
                                                }
                                            }
                                            comm => {
                                                let _ = ui_ipc.process_message(
                                                    IpcEvent::CustomCommand {
                                                        command: comm.to_string(),
                                                    },
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) => {
                            warn!("Error Reading Socket: {e}");
                            break;
                        }
                    }
                }

                Ok(Continue)
            },
        );
    }
    return Ok(());
}
