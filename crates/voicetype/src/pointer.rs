//! Where is the mouse?
//!
//! GDK cannot answer that on Wayland: the pointer position is only known for
//! the surfaces the pointer is over, and the card is click-through, so it never
//! sees the pointer.  XWayland does not help either — its pointer only moves
//! when the mouse passes over an X11 window, so it lies about where the mouse
//! really is.
//!
//! The compositor knows: it follows the mouse over every client.  It does not
//! tell anybody, though, so VoiceType gives it a small script of its own: the
//! script watches the cursor and tells the daemon over the session bus where
//! the mouse is.  The position is in the logical pixels of the desktop — the
//! same space the monitors of GDK are in.
//!
//! Without KDE Plasma (or with the scripting turned off) there is no way to
//! know, and the card stays on the monitor it is on.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use zbus::blocking::Connection;

/// The name of the service the compositor talks to.
pub const SERVICE: &str = "org.voicetype.Pointer";
/// The object of the service.
pub const PATH: &str = "/org/voicetype/Pointer";
/// The name the script of the compositor is loaded under.
pub const SCRIPT_NAME: &str = "voicetype-cursor";

/// The script of the compositor that tells us where the mouse is.
pub const SCRIPT: &str = r#"
// The mouse of the compositor, sent to VoiceType over the session bus.
function report(x, y) {
    callDBus("org.voicetype.Pointer", "/org/voicetype/Pointer",
             "org.voicetype.Pointer", "SetCursor", x, y);
}
report(workspace.cursorPos.x, workspace.cursorPos.y);
workspace.cursorPosChanged.connect(function () {
    report(workspace.cursorPos.x, workspace.cursorPos.y);
});
"#;

/// The service the compositor calls when the mouse moves.
struct PointerInterface {
    position: Arc<Mutex<Option<(f64, f64)>>>,
}

#[zbus::interface(name = "org.voicetype.Pointer")]
impl PointerInterface {
    /// The mouse moved to this point of the desktop.
    ///
    /// The compositor sends whole numbers, so the method takes them as they
    /// come.
    fn set_cursor(&mut self, x: i32, y: i32) {
        *self.position.lock().unwrap_or_else(|e| e.into_inner()) = Some((x as f64, y as f64));
    }
}

/// Where the mouse is.
pub struct PointerWatch {
    /// The connection to the session bus: it holds the name of the service and
    /// answers the calls of the compositor.  It has to live as long as the
    /// daemon, or the name goes back to the bus.
    connection: Connection,
    position: Arc<Mutex<Option<(f64, f64)>>>,
}

impl PointerWatch {
    /// Start listening for the mouse; `None` when the compositor will not say.
    ///
    /// The name of the service belongs to the daemon: when it is taken, the
    /// daemon is the one that watches the mouse and this returns `None`.
    pub fn new() -> Option<PointerWatch> {
        let connection = Connection::session().ok()?;
        let position = Arc::new(Mutex::new(None));
        let interface = PointerInterface {
            position: Arc::clone(&position),
        };
        // The name of the service belongs to the daemon: when it is taken, the
        // daemon is the one that watches the mouse and this returns `None`.
        if name_is_taken(&connection) {
            return None;
        }
        connection.request_name(SERVICE).ok()?;
        connection.object_server().at(PATH, interface).ok()?;
        let watch = PointerWatch {
            connection,
            position,
        };
        watch.load_script().ok()?;
        Some(watch)
    }

    /// Where the mouse is, in the logical pixels of the desktop.
    pub fn position(&self) -> Option<(f64, f64)> {
        *self.position.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Give the compositor its script and start it.
    fn load_script(&self) -> Result<(), String> {
        let path = script_path();
        std::fs::write(&path, SCRIPT)
            .map_err(|e| format!("the script of the compositor could not be written: {e}"))?;
        let file = path.to_string_lossy().to_string();
        // The script of an earlier run may still be loaded.
        let _ = self.connection.call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "unloadScript",
            &SCRIPT_NAME,
        );
        self.connection
            .call_method(
                Some("org.kde.KWin"),
                "/Scripting",
                Some("org.kde.kwin.Scripting"),
                "loadScript",
                &(file.clone(), SCRIPT_NAME.to_string()),
            )
            .map_err(|e| format!("the compositor did not take the script: {e}"))?;
        self.connection
            .call_method(
                Some("org.kde.KWin"),
                "/Scripting",
                Some("org.kde.kwin.Scripting"),
                "start",
                &(),
            )
            .map_err(|e| format!("the script of the compositor did not start: {e}"))?;
        Ok(())
    }
}

/// Does somebody else own the name of the service?
fn name_is_taken(connection: &Connection) -> bool {
    let Ok(proxy) = zbus::blocking::Proxy::new(
        connection,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    ) else {
        return false;
    };
    let Ok(reply) = proxy.call_method("NameHasOwner", &SERVICE) else {
        return false;
    };
    reply.body().deserialize::<bool>().unwrap_or(false)
}

/// The script of the compositor, as it is written to the disk.
pub fn script_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("{SCRIPT_NAME}.js"))
}

/// How long the daemon waits for the compositor to answer.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_calls_the_service_of_the_daemon() {
        assert!(SCRIPT.contains("org.voicetype.Pointer"));
        assert!(SCRIPT.contains("SetCursor"));
        assert!(SCRIPT.contains("cursorPosChanged"));
    }
}
