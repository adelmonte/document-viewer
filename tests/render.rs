//! Renders the README screenshot offscreen:
//! RENDER_OUT=dir [RENDER_DOC=file.pdf] [RENDER_PAGE=n] cargo test --test render -- --ignored

use document_viewer::app::{App, Startup};
use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::path::PathBuf;
use std::time::Duration;

#[test]
#[ignore]
fn render_demo() {
    let out = PathBuf::from(std::env::var("RENDER_OUT").unwrap());
    let doc = std::env::var("RENDER_DOC").map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.pdf")
    });
    let dir = std::env::temp_dir().join(format!("document-viewer-render-{}", std::process::id()));
    // SAFETY: called before any other thread is started by the test.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
        std::env::set_var("XDG_STATE_HOME", dir.join("state"));
    }
    let startup = Startup { file: Some(doc), page: std::env::var("RENDER_PAGE").ok(), find: None, fullscreen: false, presentation: false };
    let mut h: Harness<'static, App> = Harness::builder()
        .with_size(egui::vec2(1100.0, 760.0))
        .with_pixels_per_point(1.5)
        .wgpu()
        .build_eframe(|cc| App::new(cc, startup));
    let settle = |h: &mut Harness<'static, App>| {
        for _ in 0..200 {
            h.step();
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    settle(&mut h);
    h.key_press(Key::F9);
    h.key_press(Key::D);
    h.key_press(Key::F);
    settle(&mut h);
    let _ = h.query_by_label("Outline");
    h.render().unwrap().save(out.join("demo.png")).unwrap();
}
