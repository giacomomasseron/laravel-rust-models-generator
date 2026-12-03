#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel_models_generator::ModelsGeneratorServiceProvider;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A fresh, empty directory under the system temp dir.
pub fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("lmg-{}-{tag}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A test app on its own empty SQLite file, with the package's provider.
pub fn configure() -> ApplicationBuilder {
    let db = temp_dir("db").join("database.sqlite");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", format!("sqlite://{}?mode=rwc", db.display()))
        .with_providers(|providers| {
            providers.add(ModelsGeneratorServiceProvider);
        })
}

pub fn create() -> Application {
    configure().create()
}

/// Creates the `tests/fixtures/schema.sql` tables on the default connection.
pub async fn load_fixture() {
    laravel::db::default_connection()
        .unwrap()
        .query(include_str!("../fixtures/schema.sql"))
        .unprepared()
        .await
        .unwrap();
}
