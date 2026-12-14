//! Where is the mouse, and which screen is it on?
//!
//! The card follows the mouse to the screen it is on: GDK cannot see the
//! pointer on Wayland, so the X server of the session is asked.
use gtk4::prelude::*;
use voicetype::pointer::PointerWatch;

fn main() {
    gtk4::init().expect("gtk");
    let display = gtk4::gdk::Display::default().expect("a display");
    let model = display.monitors();
    let monitors: Vec<String> = (0..model.n_items())
        .filter_map(|i| model.item(i))
        .filter_map(|m| m.downcast::<gtk4::gdk::Monitor>().ok())
        .map(|m| {
            let g = m.geometry();
            format!(
                "{} ({},{}) {}x{}",
                m.connector().unwrap_or_default(),
                g.x(),
                g.y(),
                g.width(),
                g.height()
            )
        })
        .collect();
    println!("the monitors of GDK: {monitors:?}");

    let Some(mut watch) = PointerWatch::new() else {
        println!("there is no X server");
        return;
    };
    println!("the screens of the X server: {:?}", watch.outputs());
    for _ in 0..3 {
        println!("the mouse is on: {:?}", watch.output_under_pointer());
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}
