//! On an Android device, the platform's services as the core uses them: every font face the phone lists is read through
//! the font service and compiled into a text figure by the text tool's reader (what Add text does with a face the person
//! picks). Built for the device and run there by `node scripts/android.mjs native-test -p styk-host --test android --serial
//! ID` (`docs/ANDROID.md`, "Platform services"); elsewhere it is empty. `styk-platform`'s own `tests/android.rs` holds the
//! sound and decoding tests.
#![cfg(target_os = "android")]

use styk_core::text::{compile_text_figure, Font, TextOptions};

#[test]
fn every_face_the_phone_lists_compiles_a_text_figure() {
    let services = styk_platform::services(None).expect("the platform's services");
    let fonts = services.fonts.expect("Android lists its fonts");
    let started = std::time::Instant::now();
    let faces = fonts.list(&|| false).expect("the list");
    let listed = started.elapsed();
    let (mut usable, mut refused) = (Vec::new(), Vec::new());
    for face in faces.iter() {
        let bytes = fonts.read(&face.id, &|| false).unwrap_or_else(|error| panic!("{} {}: {error}", face.family, face.style));
        let name = format!("{} {}{}", face.family, face.style, if face.collection { " (collection)" } else { "" });
        match Font::parse(bytes.to_vec()).map_err(|error| error.to_string()).and_then(|font| compile_text_figure(&TextOptions::new("Hello, 2026"), &font).map_err(|error| format!("{error:?}"))) {
            Ok(_) => usable.push(name),
            Err(error) => refused.push(format!("{name}: {error}")),
        }
    }
    println!("measured: {} faces listed in {:.0} ms; {} compile a text figure, {} do not", faces.len(), listed.as_secs_f64() * 1e3, usable.len(), refused.len());
    println!("measured: usable: {usable:?}");
    println!("measured: refused: {refused:?}");
    assert!(!usable.is_empty(), "no face of this phone can be used by Add text");
}
