#[doc = include_str!("../docs/generate_widgets.md")]
#[macro_export]
macro_rules! generate_widgets {
    ($($slint_win:ty),+) => {
        use $crate::wayland_adapter::{WinHandle, SpellWin};
        #[allow(unused_imports)]
        use std::io::Write;
        $crate::macro_internal::paste! {
            $(
                struct [<$slint_win Spell>] {
                    ui: $slint_win ,
                    way: SpellWin,
                }

                impl std::fmt::Debug for [<$slint_win Spell>] {
                    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.debug_struct("Spell")
                        .field("wayland_side:", &self.way) // Add fields by name
                        .finish() // Finalize the struct formatting
                    }
                }

                impl [<$slint_win Spell>] {
                    pub fn invoke_spell(name: &str, window_conf: WindowConf) -> Self {
                        let way_win = SpellWin::invoke_spell(name, window_conf);
                        [<$slint_win Spell>] {
                            ui: $slint_win::new().unwrap(),
                            way: way_win
                        }
                    }
                    /// Internally calls [`crate::wayland_adapter::SpellWin::hide`]
                    pub fn hide(&self) {
                        self.way.hide();
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::show_again`]
                    pub fn show_again(&mut self) {
                        self.way.show_again();
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::toggle`]
                    pub fn toggle(&mut self) {
                        self.way.toggle();
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::grab_focus`]
                    pub fn grab_focus(&self) {
                        self.way.grab_focus();
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::remove_focus`]
                    pub fn remove_focus(&self) {
                        self.way.remove_focus();
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::add_input_region`]
                    pub fn add_input_region(&self, x: i32, y: i32, width: i32, height: i32) {
                        self.way.add_input_region(x, y, width, height);
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::subtract_input_region`]
                    pub fn subtract_input_region(&self, x: i32, y: i32, width: i32, height: i32) {
                        self.way.subtract_input_region(x, y, width, height);
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::add_opaque_region`]
                    pub fn add_opaque_region(&self, x: i32, y: i32, width: i32, height: i32) {
                        self.way.add_opaque_region(x, y, width, height);
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::subtract_opaque_region`]
                    pub fn subtract_opaque_region(&self, x: i32, y: i32, width: i32, height: i32) {
                        self.way.subtract_opaque_region(x, y, width, height);
                    }

                    /// Internally calls [`crate::wayland_adapter::SpellWin::set_exclusive_zone`]
                    pub fn set_exclusive_zone(&mut self, val: i32) {
                        self.way.set_exclusive_zone(val);
                    }
                    /// Returns a handle of [`crate::wayland_adapter::WinHandle`] to invoke wayland specific features.
                    pub fn get_handler(&self) -> WinHandle {
                      self.way.get_handler().clone()
                    }

                    pub fn open_popup<T: $crate::PopupSlint + 'static>(
                        &mut self,
                        popup_conf: $crate::layer_properties::popup::PopupConf,
                    ) -> Result<u32, Box<dyn std::error::Error>> {
                        self.way.open_popup::<T>(popup_conf)
                    }

                    pub fn parts(self) -> ($slint_win, SpellWin) {
                        let [<$slint_win Spell>] { ui, way } = self;
                        (ui, way)
                    }
                }

                impl std::ops::Deref for [<$slint_win Spell>] {
                    type Target = [<$slint_win>];
                    fn deref(&self) -> &Self::Target {
                        &self.ui
                    }
                }
            )+
        }
    };
}

#[doc = include_str!("../docs/cast_spell.md")]
#[macro_export]
macro_rules! cast_spell {
    // Single Window
    (
        $win:expr
        $(, notification: $noti:expr)?
        $(, registry: $regis:expr)?
        $(,)?
    ) => {{
        let (ui, way) = $win.parts();
        let mut windows = Vec::new();
        windows.push(way);

        #[allow(unused_mut)]
        let mut registry = None;

        $(
            let (ui_noti, mut way_noti) = $noti.parts();
            $crate::cast_spell!(@notification &way_noti, ui_noti);
            windows.push(Box::new(way_noti) as Box<dyn $crate::SpellAssociatedNew>);
            windows.push(way_noti);
        )?

        $(
            registry = Some($regis);
        )?

        $crate::cast_spells_new(windows, registry)
    }};

    // Multiple windows (mixed IPC / non-IPC) (Defined individually)
    (
        windows: [ $($entry:tt),+ $(,)? ]
        $(, notification: $noti:expr)?
        $(,)?
    ) => {{
        let mut windows = Vec::new();
        let mut _ui_handles: Vec<Box<dyn std::any::Any>> = Vec::new();
        $(
            let (ui_noti, mut way_noti) = $noti.parts();
            $crate::cast_spell!(@notification &way_noti, ui_noti);
            windows.push(way_noti);
        )?
        $(
            let (ui, mut way) = $crate::cast_spell!(@handle_entry $entry);
            _ui_handles.push(Box::new(ui));
            windows.push(way);
        )+
        $crate::cast_spells_new(windows)
    }};

    (
        notification: $noti:expr
        $(,)?
    ) => {{
        // let (ui, mut way) = $win.parts();
        let mut windows = Vec::new();
        let (ui_noti, mut way_noti) = $noti.parts();
        $crate::cast_spell!(@notification &way_noti, ui_noti);
        windows.push(Box::new(way_noti) as Box<dyn $crate::SpellAssociatedNew>);
        $crate::cast_spells_new(windows)
        // $crate::cast_spell!(@run x)
    }};

    // Notification Logic
    (@notification $noti:expr, $ui_noti: expr) => {
        // runs ONCE
        $crate::vault::set_notification($noti, Box::new($ui_noti)as Box<dyn $crate::vault::NotificationManager>)?
        // let _notification = &$noti;
    };

    (@run $way:expr) => {
        $crate::cast_spell_lock($way)
    };

    // SpellLock Locking
    (lock: $lock:expr) => {
        $crate::cast_spell!(@run $lock)
    };
}
