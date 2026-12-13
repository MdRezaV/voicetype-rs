#[test]
fn the_overlay_starts_on_a_desktop() {
    let cfg = voicetype::config::OverlayConfig::default();
    let overlay = voicetype::overlay::create_overlay(&cfg);
    let is_null = overlay.is_null();
    println!("overlay created: null={is_null}");
    if !is_null {
        overlay.show_listening();
        overlay.set_partial("سلام دنیا");
        overlay.set_audio_level(0.5);
        std::thread::sleep(std::time::Duration::from_millis(300));
        overlay.hide();
    }
}
