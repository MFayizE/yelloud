//! Keyboard shortcuts that work in every program.

use crate::view::{nudge, pause};
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

pub fn set(app: &AppHandle, on: bool) {
    let _ = app.global_shortcut().unregister_all();
    if !on {
        return;
    }
    type Action = fn(&AppHandle);
    let keys = Modifiers::CONTROL | Modifiers::ALT;
    let actions: [(Code, Action); 3] = [
        (Code::ArrowUp, |app| nudge(app, 10.0)),
        (Code::ArrowDown, |app| nudge(app, -10.0)),
        (Code::KeyB, |app| pause(app, None)),
    ];
    for (code, action) in actions {
        // Another program may own a combination already, which is no problem.
        let _ = app.global_shortcut().on_shortcut(
            Shortcut::new(Some(keys), code),
            move |app, _, event| {
                if event.state() == ShortcutState::Pressed {
                    action(app);
                }
            },
        );
    }
}
