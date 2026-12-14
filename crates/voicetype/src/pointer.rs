//! Where is the mouse?
//!
//! GDK cannot answer that on Wayland: the pointer position is only known for
//! the surfaces the pointer is over, and the card is click-through, so it never
//! sees the pointer.  XWayland does know — it mirrors the pointer of the whole
//! session — and RandR tells us which output the pointer is on.  So we ask
//! XWayland and match its output names with the connector names GDK gives for
//! its monitors.
//!
//! If there is no X server (a pure Wayland session), the card simply stays on
//! the monitor it was on.

use x11rb::connection::Connection as _;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// One output of the X server, with the rectangle it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputRect {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl OutputRect {
    /// Does the point fall on this output?
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && x < self.x + self.width as i32
            && y >= self.y
            && y < self.y + self.height as i32
    }
}

/// The output the given point is on.
pub fn output_at(outputs: &[OutputRect], x: i32, y: i32) -> Option<&str> {
    outputs
        .iter()
        .find(|o| o.contains(x, y))
        .map(|o| o.name.as_str())
}

/// The mouse, as the X server sees it.
pub struct PointerWatch {
    conn: RustConnection,
    screen: usize,
    root: u32,
    outputs: Vec<OutputRect>,
}

impl PointerWatch {
    /// Connect to the X server of the session; `None` when there is none.
    pub fn new() -> Option<PointerWatch> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots[screen].root;
        let mut watch = PointerWatch {
            conn,
            screen,
            root,
            outputs: Vec::new(),
        };
        watch.refresh();
        Some(watch)
    }

    /// The screen of the X server we are on.
    pub fn screen(&self) -> usize {
        self.screen
    }

    /// Read the outputs of the X server again (the layout may have changed).
    pub fn refresh(&mut self) {
        self.outputs.clear();
        let Ok(request) = self.conn.randr_get_screen_resources_current(self.root) else {
            return;
        };
        let Ok(resources) = request.reply() else {
            return;
        };
        let timestamp = resources.config_timestamp;
        for output in resources.outputs {
            let Ok(request) = self.conn.randr_get_output_info(output, timestamp) else {
                continue;
            };
            let Ok(info) = request.reply() else {
                continue;
            };
            let crtc = info.crtc;
            if crtc == 0 {
                continue; // not attached to a screen
            }
            let Ok(request) = self.conn.randr_get_crtc_info(crtc, timestamp) else {
                continue;
            };
            let Ok(crtc_info) = request.reply() else {
                continue;
            };
            self.outputs.push(OutputRect {
                name: String::from_utf8_lossy(&info.name).to_string(),
                x: crtc_info.x as i32,
                y: crtc_info.y as i32,
                width: crtc_info.width as u32,
                height: crtc_info.height as u32,
            });
        }
    }

    /// The outputs of the X server.
    pub fn outputs(&self) -> &[OutputRect] {
        &self.outputs
    }

    /// The name of the output the mouse is on.
    pub fn output_under_pointer(&mut self) -> Option<String> {
        let request = self.conn.query_pointer(self.root).ok()?;
        let pointer = request.reply().ok()?;
        let (x, y) = (pointer.root_x as i32, pointer.root_y as i32);
        output_at(&self.outputs, x, y).map(|name| name.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_outputs() -> Vec<OutputRect> {
        vec![
            OutputRect {
                name: "HDMI-A-2".into(),
                x: 0,
                y: 0,
                width: 2304,
                height: 1296,
            },
            OutputRect {
                name: "HDMI-A-1".into(),
                x: 2304,
                y: 0,
                width: 2560,
                height: 1440,
            },
        ]
    }

    #[test]
    fn the_output_of_a_point_is_found() {
        let outputs = two_outputs();
        assert_eq!(output_at(&outputs, 0, 0), Some("HDMI-A-2"));
        assert_eq!(output_at(&outputs, 2303, 1295), Some("HDMI-A-2"));
        assert_eq!(output_at(&outputs, 2304, 0), Some("HDMI-A-1"));
        assert_eq!(output_at(&outputs, 4863, 1439), Some("HDMI-A-1"));
    }

    #[test]
    fn a_point_between_the_outputs_belongs_to_nobody() {
        let mut outputs = two_outputs();
        outputs[1].y = 100;
        assert_eq!(output_at(&outputs, 3000, 50), None);
    }
}
