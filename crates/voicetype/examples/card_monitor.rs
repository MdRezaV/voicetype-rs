//! Does the card really move to the other monitor?
//!
//! It creates a layer-shell window with the geometry of the card (the same
//! anchors, the same margins, the same size) and moves it from monitor to
//! monitor, the way the overlay does when the mouse goes there.  The window
//! stays on the last monitor, so a screenshot can show where it landed.
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

const WIDTH: f64 = 360.0 + 9.0 * 2.0;
const HEIGHT: f64 = 128.0 + 9.0 * 2.0;

fn monitors() -> Vec<gtk4::gdk::Monitor> {
    let display = gtk4::gdk::Display::default().expect("a display");
    let model = display.monitors();
    (0..model.n_items())
        .filter_map(|i| model.item(i))
        .filter_map(|m| m.downcast::<gtk4::gdk::Monitor>().ok())
        .collect()
}

fn main() {
    gtk4::init().expect("gtk");
    let all = monitors();

    let window = gtk4::Window::new();
    window.set_decorated(false);
    window.set_default_size(WIDTH as i32, HEIGHT as i32);
    window.set_size_request(WIDTH as i32, HEIGHT as i32);
    window.init_layer_shell();
    window.set_namespace(Some("voicetype-probe"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_anchor(Edge::Bottom, true);
    window.set_margin(Edge::Bottom, 50);
    let area = gtk4::DrawingArea::new();
    area.set_content_width(WIDTH as i32);
    area.set_content_height(HEIGHT as i32);
    area.set_draw_func(|_area, cr, width, height| {
        cr.set_source_rgb(0.9, 0.2, 0.3);
        cr.paint().unwrap();
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.move_to(10.0, 10.0);
        cr.show_text(&format!("{width}x{height}")).unwrap();
    });
    window.set_child(Some(&area));
    window.present();

    while glib::MainContext::default().iteration(false) {}
    println!(
        "the window is on: {:?}",
        window.monitor().and_then(|m| m.connector())
    );

    // The last monitor, so a screenshot shows where the card landed.
    let target = all.last().expect("a monitor");
    println!("moving to {:?}", target.connector());
    gtk4_layer_shell::LayerShell::set_monitor(&window, Some(target));
    for _ in 0..400 {
        while glib::MainContext::default().iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!(
        "the window is on: {:?}",
        window.monitor().and_then(|m| m.connector())
    );
}
