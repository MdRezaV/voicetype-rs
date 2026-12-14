//! Where is the mouse, and which screen is it on?
//!
//! The compositor follows the mouse over every client, but it tells nobody.
//! VoiceType gives it a small script of its own, and the script tells the
//! daemon where the mouse is.
use gtk4::prelude::*;
use voicetype::pointer::PointerWatch;

fn main() {
    gtk4::init().expect("gtk");
    let Some(watch) = PointerWatch::new() else {
        println!("the compositor does not say where the mouse is");
        return;
    };
    let display = gtk4::gdk::Display::default().expect("a display");
    let model = display.monitors();
    let screens: Vec<String> = (0..model.n_items())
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
    println!("the screens of the desktop: {screens:?}");
    for _ in 0..10 {
        println!("the mouse is at: {:?}", watch.position());
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}
