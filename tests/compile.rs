mod common;

use std::fs;
use std::path::Path;

use laravel_models_generator::write::cargo_check;

/// The golden models compile against laravel-rust in a fresh crate. Slow (it builds the
/// framework once into `target/compile-fixture`): `cargo test --features sqlite --test compile -- --ignored`.
#[test]
#[ignore = "builds laravel-rust; run with --ignored"]
fn golden_output_compiles() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let krate = common::temp_dir("compile");
    fs::write(
        krate.join("Cargo.toml"),
        "[package]\nname = \"fixture_app\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n[dependencies]\nlaravel-rust = { version = \"0.1\", default-features = false, features = [\"database-sqlite\"] }\nserde_json = \"1\"\n\n[workspace]\n",
    )
    .unwrap();
    fs::create_dir_all(krate.join(".cargo")).unwrap();
    let target = root.join("target/compile-fixture");
    fs::write(krate.join(".cargo/config.toml"), format!("[build]\ntarget-dir = {:?}\n", target.display().to_string())).unwrap();
    fs::create_dir_all(krate.join("src/models")).unwrap();
    fs::write(krate.join("src/lib.rs"), "pub mod models;\n").unwrap();
    for entry in fs::read_dir(root.join("tests/golden")).unwrap() {
        let path = entry.unwrap().path();
        fs::copy(&path, krate.join("src/models").join(path.file_name().unwrap())).unwrap();
    }

    if let Err(errors) = cargo_check(&krate) {
        panic!("generated models don't compile:\n{errors}");
    }
}
