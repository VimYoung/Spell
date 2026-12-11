pub enum IpcEvent {
    GetType { key: String },
    ChangeVal { key: String, val: String },
    CustomCommand { command: String },
}
