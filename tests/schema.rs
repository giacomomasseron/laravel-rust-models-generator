mod common;

use laravel_models_generator::schema::{ForeignKeySchema, read};

#[laravel::test(app = common::create)]
async fn reads_sqlite_fixture() {
    common::load_fixture().await;
    let tables = read(&laravel::db::default_connection().unwrap(), None, false).await.unwrap();
    let names: Vec<&str> = tables.iter().map(|t| t.name.as_str()).collect();
    for n in ["users", "types", "countries", "posts", "tags", "post_tag", "videos", "comments", "options", "images", "documents", "logs", "migrations"] {
        assert!(names.contains(&n), "{n} missing from {names:?}");
    }
    assert!(!names.iter().any(|n| n.starts_with("sqlite_")), "{names:?}");
    let t = |n: &str| tables.iter().find(|t| t.name == n).unwrap();

    assert_eq!(t("posts").primary_key, ["id"]);
    assert_eq!(t("documents").primary_key, ["uuid"]);
    assert!(t("logs").primary_key.is_empty());
    assert!(t("post_tag").primary_key.is_empty());

    let fk = |column: &str, table: &str| ForeignKeySchema {
        columns: vec![column.into()],
        foreign_table: table.into(),
        foreign_columns: vec!["id".into()],
    };
    let mut fks = t("posts").foreign_keys.clone();
    fks.sort_by(|a, b| a.columns.cmp(&b.columns));
    let country = ForeignKeySchema { foreign_columns: vec!["code".into()], ..fk("country_code", "countries") };
    assert_eq!(fks, [fk("author_id", "users"), country, fk("created_by", "users"), fk("editor_id", "users"), fk("parent_id", "posts"), fk("type_id", "types")]);

    let posts = t("posts");
    let column_names: Vec<&str> = posts.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(column_names, ["id", "author_id", "editor_id", "parent_id", "title", "body", "type", "votes", "price", "created_at", "updated_at", "deleted_at", "type_id", "country_code", "opens_at", "created_by"]);
    let col = |n: &str| posts.columns.iter().find(|c| c.name == n).unwrap();
    assert!(col("votes").default.is_some() && !col("votes").nullable);
    assert!(col("editor_id").nullable);
    assert!(col("id").auto_increment);
    assert!(!t("tags").is_view);
}
