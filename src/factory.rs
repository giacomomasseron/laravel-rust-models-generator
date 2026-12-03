//! Factory definitions: every required column gets a fake value, picked by column name first
//! (like the PHP package's `Fake*` generators), then by Rust type.

use std::collections::HashSet;

use crate::naming;
use crate::Config;
use crate::model::{FactoryField, Model, Relation, RelationKind};

/// Put above a value that stands in for a parent row, because no factory can create the parent.
pub const FK_NOTE: &str = "shortcut: may violate the foreign key, set it in your seeder";

/// Fake values for `String` columns, by column name.
const BY_NAME: &[(&str, &str)] = &[
    ("name", "fake.name()"),
    ("first_name", "fake.first_name()"),
    ("last_name", "fake.last_name()"),
    ("username", "fake.user_name()"),
    ("user_name", "fake.user_name()"),
    ("email", "fake.unique().email()"),
    ("title", "fake.sentence()"),
    ("slug", "fake.slug()"),
    ("url", "fake.url()"),
    ("phone", "fake.phone_number()"),
    ("phone_number", "fake.phone_number()"),
    ("city", "fake.city()"),
    ("country", "fake.country()"),
    ("company", "fake.company()"),
    ("address", "fake.street_address()"),
    ("street_address", "fake.street_address()"),
    ("postal_code", "fake.postal_code()"),
    ("zip", "fake.postal_code()"),
    ("body", "fake.paragraph()"),
    ("content", "fake.paragraph()"),
    ("description", "fake.paragraph()"),
];

/// Sets `factory` on every model that isn't a view or in `exclude_factories`.
/// `hand_owned_factories` names hand-owned models whose file declares a factory.
pub fn add_factories(models: &mut [Model], config: &Config, hand_owned_factories: &HashSet<String>) {
    let gets_factory = |m: &Model| !m.is_view && !config.exclude_factories.contains(&m.table);
    let with_factory: HashSet<String> =
        models.iter().filter(|m| gets_factory(m)).map(|m| m.name.clone()).chain(hand_owned_factories.iter().cloned()).collect();
    for model in models.iter_mut() {
        if gets_factory(model) {
            model.factory = Some(definition(model, &with_factory));
        }
    }
}

fn definition(model: &Model, with_factory: &HashSet<String>) -> Vec<FactoryField> {
    let field = |ident: &str, expr: String, note: Option<&str>| FactoryField { ident: ident.to_owned(), expr, note: note.map(String::from) };
    // A parent created by its own factory, never this model's (that would recurse forever).
    let parent_factory = |target: &str| (with_factory.contains(target) && target != model.name).then(|| format!("{target}::factory()"));
    let mut fields = vec![];

    for column in &model.fields {
        // Nullable and defaulted columns may be left out; the framework fills the timestamps.
        if column.nullable || column.default || matches!(column.column.as_str(), "created_at" | "updated_at") {
            continue;
        }
        // Integer keys come from the database, and Uuid/Ulid keys are generated on create.
        if column.is_key && column.ty != "String" {
            continue;
        }
        if let Some(morph) = morph_to_of(model, &column.column) {
            if column.column.ends_with("_id") {
                continue; // handled with its `_type` column
            }
            let variants = model.morph_enums.iter().find(|e| e.name == morph.target).map(|e| e.variants.as_slice()).unwrap_or_default();
            match variants.iter().find_map(|v| parent_factory(v)) {
                Some(expr) => fields.push(field(&morph.name, expr, None)),
                None => {
                    let parent = variants.first().map(String::as_str).unwrap_or_default();
                    fields.push(field(&column.ident, format!("MorphType::of::<{parent}>()"), Some(FK_NOTE)));
                    let id = model.fields.iter().find(|f| f.column == format!("{}_id", morph.name));
                    if let Some(id) = id.filter(|id| !id.nullable) {
                        fields.push(field(&id.ident, fake_value(&id.column, &id.ty), Some(FK_NOTE)));
                    }
                }
            }
            continue;
        }
        if let Some(parent) = belongs_to_of(model, &column.column) {
            match parent_factory(&parent.target) {
                Some(expr) => fields.push(field(&parent.name, expr, None)),
                None => fields.push(field(&column.ident, fake_value(&column.column, &column.ty), Some(FK_NOTE))),
            }
            continue;
        }
        let expr = if column.is_key { "fake.alphanumeric(16)".to_owned() } else { fake_value(&column.column, &column.ty) };
        fields.push(field(&column.ident, expr, None));
    }

    fields
}

/// The `belongs_to` reading `column`.
fn belongs_to_of<'a>(model: &'a Model, column: &str) -> Option<&'a Relation> {
    model.relations.iter().find(|r| {
        r.kind == RelationKind::BelongsTo
            && r.args.iter().find(|(k, _)| *k == "foreign_key").map_or(format!("{}_id", r.name.trim_start_matches("r#")), |(_, v)| v.clone())
                == naming::field_ident(column).0
    })
}

/// The `morph_to` reading `column` as its `_type` or `_id` column.
fn morph_to_of<'a>(model: &'a Model, column: &str) -> Option<&'a Relation> {
    model.relations.iter().find(|r| {
        let morph = r.name.trim_start_matches("r#");
        r.kind == RelationKind::MorphTo && (column == format!("{morph}_type") || column == format!("{morph}_id"))
    })
}

/// A fake value expression for a column, by name for strings, then by type.
pub fn fake_value(column: &str, ty: &str) -> String {
    if ty == "String" {
        if let Some((_, expr)) = BY_NAME.iter().find(|(name, _)| *name == column) {
            return (*expr).to_owned();
        }
    }
    match ty {
        "String" => "fake.word()",
        "PasswordHash" => "\"password\"",
        "i64" => "fake.number(1..=100)",
        "f64" => "fake.float(0.0..=100.0)",
        "f32" => "fake.float(0.0..=100.0) as f32",
        "Decimal" => "fake.decimal(1..=999, 2)",
        "bool" => "fake.boolean(50)",
        "Timestamp" => "fake.past(30.days())",
        "civil::Date" => "fake.past_date(30.days())",
        "Uuid" => "fake.uuid()",
        "Ulid" => "fake.ulid()",
        "serde_json::Value" => "serde_json::json!({})",
        "Vec<u8>" => "Vec::<u8>::new()",
        "IpAddr" => "std::net::IpAddr::from([127, 0, 0, 1])",
        // `create!` setters take `impl FillValue<T>`, so the type must be spelled out.
        _ => return format!("<{ty}>::default()"),
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::model::fixtures::tables;
    use crate::model::build;
    use crate::relations::add_relations;
    use crate::types::Driver;

    fn config() -> Config {
        let mut config = Config::default();
        config.exclude_factories.clear();
        config.morphs.insert("posts".into(), "commentable".into());
        config.morphs.insert("videos".into(), "commentable".into());
        config
    }
    fn run(config: &Config) -> Vec<Model> {
        let tables = tables();
        let mut notes = vec![];
        let mut models = build(Driver::Sqlite, &tables, config, None, &mut notes);
        add_relations(&mut models, &tables, config, &HashSet::new(), &Default::default(), &mut notes);
        add_factories(&mut models, config, &HashSet::new());
        models
    }
    fn factory<'a>(models: &'a [Model], name: &str) -> &'a [FactoryField] {
        models.iter().find(|m| m.name == name).unwrap().factory.as_deref().unwrap_or_else(|| panic!("{name} has no factory"))
    }
    fn get<'a>(fields: &'a [FactoryField], ident: &str) -> &'a FactoryField {
        fields.iter().find(|f| f.ident == ident).unwrap_or_else(|| panic!("no {ident} in {fields:?}"))
    }
    fn idents(fields: &[FactoryField]) -> Vec<&str> {
        fields.iter().map(|f| f.ident.as_str()).collect()
    }

    #[test]
    fn required_columns_only() {
        let models = run(&config());
        let post = factory(&models, "Post");
        assert_eq!(idents(post), ["author", "parent_id", "title"]);
        assert_eq!(get(post, "title").expr, "fake.sentence()");
    }

    #[test]
    fn fk_uses_related_factory() {
        let models = run(&config());
        assert_eq!(get(factory(&models, "Post"), "author").expr, "User::factory()");

        let mut config = config();
        config.exclude_factories.push("users".into());
        let models = run(&config);
        let author = get(factory(&models, "Post"), "author_id");
        assert_eq!(author.expr, "fake.number(1..=100)");
        assert_eq!(author.note.as_deref(), Some(FK_NOTE));
    }

    #[test]
    fn hand_owned_factory_target() {
        let mut config = config();
        config.except.push("users".into());
        let tables = tables();
        let mut notes = vec![];
        let hand_owned: HashSet<String> = ["User".to_string()].into();
        let mut models = build(Driver::Sqlite, &tables, &config, None, &mut notes);
        add_relations(&mut models, &tables, &config, &hand_owned, &Default::default(), &mut notes);
        add_factories(&mut models, &config, &hand_owned);
        assert_eq!(get(factory(&models, "Post"), "author").expr, "User::factory()");
    }

    #[test]
    fn self_reference_does_not_recurse() {
        let models = run(&config());
        let parent = get(factory(&models, "Post"), "parent_id");
        assert_eq!(parent.expr, "fake.number(1..=100)");
        assert_eq!(parent.note.as_deref(), Some(FK_NOTE));
        assert!(!factory(&models, "Post").iter().any(|f| f.expr == "Post::factory()"));
    }

    #[test]
    fn morph_to_uses_first_parent_factory() {
        let models = run(&config());
        let comment = factory(&models, "Comment");
        assert_eq!(idents(comment), ["body", "commentable"]);
        assert_eq!(get(comment, "commentable").expr, "Post::factory()");
    }

    #[test]
    fn morph_to_fallback_uses_morph_type_of() {
        let mut config = config();
        config.exclude_factories = vec!["posts".into(), "videos".into()];
        let models = run(&config);
        let comment = factory(&models, "Comment");
        assert_eq!(get(comment, "commentable_type").expr, "MorphType::of::<Post>()");
        assert_eq!(get(comment, "commentable_type").note.as_deref(), Some(FK_NOTE));
        assert_eq!(get(comment, "commentable_id").expr, "fake.number(1..=100)");
    }

    #[test]
    fn by_name_then_type() {
        let models = run(&config());
        let user = factory(&models, "User");
        assert_eq!(get(user, "name").expr, "fake.name()");
        assert_eq!(get(user, "email").expr, "fake.unique().email()");
        assert_eq!(get(user, "password").expr, "\"password\"");
        for (column, ty, expr) in [
            ("misc", "String", "fake.word()"),
            ("active", "bool", "fake.boolean(50)"),
            ("published_at", "Timestamp", "fake.past(30.days())"),
            ("amount", "Decimal", "fake.decimal(1..=999, 2)"),
            ("token", "Uuid", "fake.uuid()"),
            ("settings", "serde_json::Value", "serde_json::json!({})"),
            ("plan", "crate::enums::Plan", "<crate::enums::Plan>::default()"),
            ("opens_at", "civil::Time", "<civil::Time>::default()"),
            ("remember_token", "RememberToken", "<RememberToken>::default()"),
            ("count", "i64", "fake.number(1..=100)"),
            ("email", "i64", "fake.number(1..=100)"),
        ] {
            assert_eq!(fake_value(column, ty), expr, "{column}: {ty}");
        }
    }

    #[test]
    fn uuid_key_not_in_factory() {
        let mut config = config();
        config.column_types.insert("documents.uuid".into(), "Uuid".into());
        let models = run(&config);
        assert!(factory(&models, "Document").is_empty());
    }

    #[test]
    fn excluded_tables_have_none() {
        let mut config = config();
        config.exclude_factories = Config::default().exclude_factories;
        let models = run(&config);
        assert!(models.iter().find(|m| m.name == "User").unwrap().factory.is_none());
        assert!(models.iter().find(|m| m.name == "Post").unwrap().factory.is_some());
    }
}
