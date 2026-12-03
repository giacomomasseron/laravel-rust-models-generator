//! The generator's view of a model: fields, key and attributes built from a table. Relationships
//! and factories are added by `relations` and `factory`.

use laravel::str::Str;
use regex::Regex;

use crate::Config;
use crate::naming;
use crate::schema::{ColumnSchema, TableSchema};
use crate::types::{self, Driver};

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub table: String,
    pub name: String,
    pub stem: String,
    pub is_view: bool,
    pub table_attr: bool,
    pub connection: Option<String>,
    pub morph_name: Option<String>,
    /// The key field's ident.
    pub key: String,
    pub fields: Vec<Field>,
    pub relations: Vec<Relation>,
    pub morph_enums: Vec<MorphEnum>,
    pub factory: Option<Vec<FactoryField>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub ident: String,
    pub column: String,
    /// The ident differs from the column, so the field needs `#[column("..")]`.
    pub rename: bool,
    /// The type without `Option`.
    pub ty: String,
    pub nullable: bool,
    pub default: bool,
    pub is_key: bool,
    pub serde_skip: bool,
    pub comment: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Relation {
    pub kind: RelationKind,
    pub name: String,
    /// The related model, or the morph enum for `MorphTo`.
    pub target: String,
    pub optional: bool,
    /// Attribute arguments that differ from the framework's conventions.
    pub args: Vec<(&'static str, String)>,
    /// `Comment::commentable` for `MorphMany`.
    pub morph_source: Option<String>,
}

/// Declaration order is the order relationships appear in a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelationKind {
    BelongsTo,
    HasMany,
    BelongsToMany,
    MorphTo,
    MorphMany,
}

impl RelationKind {
    /// The attribute name: `belongs_to`, `has_many`, ...
    pub fn attr(self) -> &'static str {
        match self {
            Self::BelongsTo => "belongs_to",
            Self::HasMany => "has_many",
            Self::BelongsToMany => "belongs_to_many",
            Self::MorphTo => "morph_to",
            Self::MorphMany => "morph_many",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MorphEnum {
    pub name: String,
    pub variants: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FactoryField {
    pub ident: String,
    pub expr: String,
    pub note: Option<String>,
}

/// One model per table and (when on) view, skipping `except` tables, tables without a
/// single-column primary key, and views without an `id` column. Skips and unmapped types are
/// reported in `notes`. `connection` is the already-resolved connection name.
pub fn build(driver: Driver, tables: &[TableSchema], config: &Config, connection: Option<&str>, notes: &mut Vec<String>) -> Vec<Model> {
    let excluded = ColumnFilter::new(&config.exclude_columns, notes);
    let mut models = Vec::new();

    for table in tables {
        if config.except.contains(&table.name) {
            continue;
        }
        let key = if table.is_view {
            if !table.columns.iter().any(|c| c.name == "id") {
                notes.push(format!("Skipped view {}: a model needs an `id` column.", table.name));
                continue;
            }
            "id".to_owned()
        } else {
            match table.primary_key.as_slice() {
                [key] => key.clone(),
                _ => {
                    notes.push(format!("Skipped {}: a model needs a single-column primary key.", table.name));
                    continue;
                }
            }
        };

        let fields: Vec<Field> = table
            .columns
            .iter()
            .filter(|c| c.name == key || !excluded.matches(&c.name))
            .map(|c| {
                let (ident, rename) = naming::field_ident(&c.name);
                let is_key = c.name == key;
                let ty = column_type(driver, &table.name, c, config, notes);
                let serde_skip = matches!(ty.as_str(), "PasswordHash" | "RememberToken");
                Field {
                    ident,
                    column: c.name.clone(),
                    rename,
                    ty,
                    // SQLite reports an `integer primary key` as nullable.
                    nullable: c.nullable && !is_key,
                    default: c.default.is_some() && !c.auto_increment && !is_key,
                    is_key,
                    serde_skip,
                    comment: c.comment.clone().filter(|comment| config.comments && !comment.is_empty()),
                }
            })
            .collect();

        let name = naming::model_name(&table.name, &config.table_prefix);
        models.push(Model {
            table: table.name.clone(),
            stem: naming::file_stem(&name),
            is_view: table.is_view,
            table_attr: config.table || table.name != name.snake().plural(),
            connection: connection.filter(|_| config.connection).map(String::from),
            morph_name: config.morph_names.get(&table.name).cloned(),
            key: fields.iter().find(|f| f.is_key).map(|f| f.ident.clone()).unwrap_or_default(),
            name,
            fields,
            relations: vec![],
            morph_enums: vec![],
            factory: None,
        });
    }

    models
}

/// `column_types`, then `password`/`remember_token`, then the native type.
fn column_type(driver: Driver, table: &str, column: &ColumnSchema, config: &Config, notes: &mut Vec<String>) -> String {
    if let Some(ty) = config.column_types.get(&format!("{table}.{}", column.name)) {
        return ty.clone();
    }
    let Some(ty) = types::rust_type(driver, &column.type_name) else {
        notes.push(format!("{table}.{}: no Rust type for `{}`, using String.", column.name, column.type_name));
        return "String".to_owned();
    };
    match (ty, column.name.as_str()) {
        ("String", "password") => "PasswordHash",
        ("String", "remember_token") => "RememberToken",
        _ => ty,
    }
    .to_owned()
}

/// `exclude_columns`: exact names, or `/pattern/flags` regexes.
struct ColumnFilter {
    names: Vec<String>,
    patterns: Vec<Regex>,
}

impl ColumnFilter {
    fn new(entries: &[String], notes: &mut Vec<String>) -> Self {
        let mut filter = Self { names: vec![], patterns: vec![] };
        for entry in entries {
            let regex = entry.strip_prefix('/').and_then(|rest| rest.rsplit_once('/')).map(|(pattern, flags)| {
                let flags: String = flags.chars().filter(|f| "imsx".contains(*f)).collect();
                Regex::new(&if flags.is_empty() { pattern.to_owned() } else { format!("(?{flags}){pattern}") })
            });
            match regex {
                Some(Ok(regex)) => filter.patterns.push(regex),
                Some(Err(error)) => {
                    notes.push(format!("exclude_columns: `{entry}` is not a valid regex ({error}), matching it exactly."));
                    filter.names.push(entry.clone());
                }
                None => filter.names.push(entry.clone()),
            }
        }
        filter
    }

    fn matches(&self, column: &str) -> bool {
        self.names.iter().any(|n| n == column) || self.patterns.iter().any(|p| p.is_match(column))
    }
}

/// The core tables of `tests/fixtures/schema.sql`, as SQLite reports them.
#[cfg(test)]
pub(crate) mod fixtures {
    use crate::schema::{ColumnSchema, ForeignKeySchema, TableSchema};

    pub(crate) fn col(name: &str, ty: &str) -> ColumnSchema {
        ColumnSchema { name: name.into(), type_name: ty.into(), nullable: false, default: None, auto_increment: false, comment: None }
    }
    pub(crate) fn null(name: &str, ty: &str) -> ColumnSchema {
        ColumnSchema { nullable: true, ..col(name, ty) }
    }
    fn default(name: &str, ty: &str, value: &str) -> ColumnSchema {
        ColumnSchema { default: Some(value.into()), ..col(name, ty) }
    }
    fn id() -> ColumnSchema {
        ColumnSchema { auto_increment: true, ..col("id", "INTEGER") }
    }
    fn fk(column: &str, table: &str) -> ForeignKeySchema {
        ForeignKeySchema { columns: vec![column.into()], foreign_table: table.into(), foreign_columns: vec!["id".into()] }
    }
    pub(crate) fn table(name: &str, columns: Vec<ColumnSchema>, key: &[&str], foreign_keys: Vec<ForeignKeySchema>) -> TableSchema {
        TableSchema { name: name.into(), is_view: false, columns, primary_key: key.iter().map(|k| k.to_string()).collect(), foreign_keys }
    }

    pub(crate) fn tables() -> Vec<TableSchema> {
        let stamps = || [null("created_at", "DATETIME"), null("updated_at", "DATETIME")];
        vec![
            table("users", [id(), col("name", "VARCHAR(255)"), col("email", "VARCHAR(255)"), col("password", "VARCHAR(255)"), null("remember_token", "VARCHAR(100)")].into_iter().chain(stamps()).collect(), &["id"], vec![]),
            table(
                "posts",
                [id(), col("author_id", "INTEGER"), null("editor_id", "INTEGER"), col("parent_id", "INTEGER"), col("title", "VARCHAR(255)"), null("body", "TEXT"), default("type", "VARCHAR(20)", "'article'"), default("votes", "INTEGER", "0"), null("price", "NUMERIC")]
                    .into_iter()
                    .chain(stamps())
                    .chain([null("deleted_at", "DATETIME")])
                    .collect(),
                &["id"],
                vec![fk("author_id", "users"), fk("editor_id", "users"), fk("parent_id", "posts")],
            ),
            table("tags", vec![id(), col("name", "VARCHAR(255)")], &["id"], vec![]),
            table("post_tag", vec![col("post_id", "INTEGER"), col("tag_id", "INTEGER")], &[], vec![fk("post_id", "posts"), fk("tag_id", "tags")]),
            table("videos", vec![id(), col("title", "VARCHAR(255)")], &["id"], vec![]),
            table("comments", [id(), col("body", "TEXT"), col("commentable_type", "VARCHAR(255)"), col("commentable_id", "INTEGER")].into_iter().chain(stamps()).collect(), &["id"], vec![]),
            table("documents", vec![col("uuid", "VARCHAR(36)"), null("query", "VARCHAR(255)")], &["uuid"], vec![]),
            table("logs", vec![null("message", "TEXT")], &[], vec![]),
            table("migrations", vec![id(), col("migration", "VARCHAR(255)")], &["id"], vec![]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn run(tables: &[TableSchema], config: &Config) -> (Vec<Model>, Vec<String>) {
        let mut notes = vec![];
        let models = build(Driver::Sqlite, tables, config, None, &mut notes);
        (models, notes)
    }
    fn model<'a>(models: &'a [Model], name: &str) -> &'a Model {
        models.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("no model {name}"))
    }
    fn field<'a>(model: &'a Model, ident: &str) -> &'a Field {
        model.fields.iter().find(|f| f.ident == ident).unwrap_or_else(|| panic!("no field {ident}"))
    }

    #[test]
    fn skips_tables_without_single_key() {
        let (models, notes) = run(&tables(), &Config::default());
        assert!(!models.iter().any(|m| m.table == "logs" || m.table == "post_tag"));
        assert!(notes.iter().any(|n| n.contains("logs")), "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("post_tag")), "{notes:?}");
    }

    #[test]
    fn skips_excepted() {
        let (models, _) = run(&tables(), &Config::default());
        assert!(!models.iter().any(|m| m.table == "migrations"));
        assert_eq!(models.len(), 6);
    }

    #[test]
    fn key_attr_only_when_not_id() {
        let (models, _) = run(&tables(), &Config::default());
        assert_eq!(model(&models, "Document").key, "uuid");
        assert_eq!(model(&models, "Post").key, "id");
        assert!(field(model(&models, "Document"), "uuid").is_key);
    }

    #[test]
    fn fields_map_types_and_nullability() {
        let (models, _) = run(&tables(), &Config::default());
        let post = model(&models, "Post");
        assert_eq!((field(post, "editor_id").ty.as_str(), field(post, "editor_id").nullable), ("i64", true));
        assert!(field(post, "votes").default);
        let id = field(post, "id");
        assert!(id.is_key && !id.default && !id.nullable);
        assert_eq!(field(post, "price").ty, "Decimal");
        assert_eq!(field(post, "created_at").ty, "Timestamp");
    }

    #[test]
    fn password_and_remember_token() {
        let (models, _) = run(&tables(), &Config::default());
        let user = model(&models, "User");
        let (password, token) = (field(user, "password"), field(user, "remember_token"));
        assert_eq!((password.ty.as_str(), password.serde_skip, password.nullable), ("PasswordHash", true, false));
        assert_eq!((token.ty.as_str(), token.serde_skip, token.nullable), ("RememberToken", true, true));
    }

    #[test]
    fn column_types_override_wins() {
        let mut config = Config::default();
        config.column_types.insert("documents.uuid".into(), "Uuid".into());
        let (models, _) = run(&tables(), &config);
        assert_eq!(field(model(&models, "Document"), "uuid").ty, "Uuid");
    }

    #[test]
    fn exclude_columns_exact_and_regex() {
        let mut config = Config::default();
        config.exclude_columns = vec!["body".into(), "/^PRI/i".into()];
        let (models, _) = run(&tables(), &config);
        let post = model(&models, "Post");
        assert!(!post.fields.iter().any(|f| f.column == "body" || f.column == "price"));
        assert!(post.fields.iter().any(|f| f.column == "title"));
    }

    #[test]
    fn reserved_column_renamed() {
        let (models, _) = run(&tables(), &Config::default());
        let query = field(model(&models, "Document"), "query_");
        assert!(query.rename && query.column == "query");
        assert!(field(model(&models, "Post"), "type_").rename);
    }

    #[test]
    fn unmapped_type_warns() {
        let mut tables = tables();
        tables[1].columns.push(null("search", "tsvector"));
        let (models, notes) = run(&tables, &Config::default());
        assert_eq!(field(model(&models, "Post"), "search").ty, "String");
        assert!(notes.iter().any(|n| n.contains("posts.search") && n.contains("tsvector")), "{notes:?}");
    }

    #[test]
    fn table_attr_follows_config() {
        let mut config = Config::default();
        config.table = false;
        let (models, _) = run(&tables(), &config);
        assert!(!model(&models, "Post").table_attr);
        config.table_prefix = "wp_".into();
        let (models, _) = run(&[table("wp_posts", vec![col("id", "INTEGER")], &["id"], vec![])], &config);
        assert!(model(&models, "Post").table_attr);
        let (models, _) = run(&tables(), &Config::default());
        assert!(model(&models, "Post").table_attr);
    }

    #[test]
    fn connection_attr() {
        let mut config = Config::default();
        let mut notes = vec![];
        let models = build(Driver::Sqlite, &tables(), &config, Some("reporting"), &mut notes);
        assert_eq!(model(&models, "Post").connection.as_deref(), Some("reporting"));
        assert_eq!(model(&build(Driver::Sqlite, &tables(), &config, None, &mut notes), "Post").connection, None);
        config.connection = false;
        assert_eq!(model(&build(Driver::Sqlite, &tables(), &config, Some("reporting"), &mut notes), "Post").connection, None);
    }

    #[test]
    fn comments_follow_config() {
        let mut tables = tables();
        tables[2].columns[1].comment = Some("The tag's label".into());
        let (models, _) = run(&tables, &Config::default());
        assert_eq!(field(model(&models, "Tag"), "name").comment.as_deref(), Some("The tag's label"));
        let mut config = Config::default();
        config.comments = false;
        let (models, _) = run(&tables, &config);
        assert_eq!(field(model(&models, "Tag"), "name").comment, None);
    }

    #[test]
    fn morph_name_from_config() {
        let mut config = Config::default();
        config.morph_names.insert("posts".into(), "App\\Models\\Post".into());
        let (models, _) = run(&tables(), &config);
        assert_eq!(model(&models, "Post").morph_name.as_deref(), Some("App\\Models\\Post"));
        assert_eq!(model(&models, "Tag").morph_name, None);
    }
}
