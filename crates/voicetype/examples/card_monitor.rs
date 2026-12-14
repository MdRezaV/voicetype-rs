//! Does the card really move to the other monitor?
//!
//! It creates a layer-shell window (the same kind of surface the card is) and
//! moves it to the other monitor, the way the overlay does when the mouse goes
//! there.
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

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
    println!("the monitors: {all:?}");

    let window = gtk4::Window::new();
    window.set_decorated(false);
    window.set_default_size(200, 80);
    window.init_layer_shell();
    window.set_namespace(Some("voicetype-probe"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_anchor(Edge::Bottom, true);
    window.set_margin(Edge::Bottom, 40);
    window.present();

    // let the surface settle
    while glib::MainContext::default().iteration(false) {}
    println!(
        "the window is on: {:?}",
        window.monitor().and_then(|m| m.connector())
    );

    for monitor in all {
        let name = monitor.connector().unwrap_or_default();
        gtk4_layer_shell::LayerShell::set_monitor(&window, Some(&monitor));
        while glib::MainContext::default().iteration(false) {}
        println!(
            "asked for {name}, the window is on: {:?}",
            window.monitor().and_then(|m| m.connector())
        );
    }
}
