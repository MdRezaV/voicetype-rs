use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

fn main() {
    let ok = gtk4::init();
    println!("gtk init: {ok:?}");
    let window = gtk4::Window::new();
    println!(
        "layer shell supported: {}",
        gtk4_layer_shell::is_supported()
    );
    println!("protocol version: {}", gtk4_layer_shell::protocol_version());
    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_exclusive_zone(-1);
    window.set_anchor(Edge::Bottom, true);
    println!("is layer window: {}", window.is_layer_window());
    println!("layer: {:?}", window.layer());
    window.present();
    std::thread::sleep(std::time::Duration::from_millis(800));
    println!(
        "after present, is layer window: {}",
        window.is_layer_window()
    );
}
