mod common;

use std::fs;
use std::path::Path;

use laravel_models_generator::Config;
use laravel_models_generator::generate::{Options, plan};
use laravel_models_generator::schema::read;
use laravel_models_generator::write::apply;

/// The SQLite fixture generates exactly `tests/golden/*`. Run with `BLESS=1` to rewrite them.
#[laravel::test(app = common::create)]
async fn sqlite_fixture_matches_golden() {
    common::load_fixture().await;
    let db = laravel::db::default_connection().unwrap();
    let tables = read(&db, None, false).await.unwrap();

    let mut config = Config::default();
    config.connection = false;
    config.exclude_factories = vec!["options".into()];
    config.exclude_columns = vec!["created_by".into()];
    config.morphs.insert("posts".into(), "commentable".into());
    config.morphs.insert("videos".into(), "commentable".into());
    config.morphs.insert("options".into(), "imageable".into());
    config.column_types.insert("documents.uuid".into(), "Uuid".into());

    let dir = common::temp_dir("golden");
    let options = Options { connection: None, table: None, factories: true };
    apply(&plan(db.driver(), &tables, &config, &options, &dir).unwrap(), || Ok(())).unwrap();

    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let files = |dir: &Path| {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    };
    if std::env::var_os("BLESS").is_some() {
        let _ = fs::remove_dir_all(&golden);
        fs::create_dir_all(&golden).unwrap();
        for name in files(&dir) {
            fs::copy(dir.join(&name), golden.join(&name)).unwrap();
        }
    }
    assert_eq!(files(&dir), files(&golden));
    for name in files(&golden) {
        let (actual, expected) = (fs::read_to_string(dir.join(&name)).unwrap(), fs::read_to_string(golden.join(&name)).unwrap());
        assert_eq!(actual, expected, "{name} differs from tests/golden/{name}");
    }
}
