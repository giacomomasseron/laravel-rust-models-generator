//! Model file text. Output is laid out the way rustfmt would format it.

use std::collections::BTreeSet;

use crate::model::{Model, RelationKind};
use crate::types::import_for;
use crate::write::MARKER;

/// The whole model file: marker, imports, morph enums, the struct and its factory.
pub fn model_file(model: &Model) -> String {
    let mut out = format!("{MARKER}\n{}\n", imports(model));

    for morph in &model.morph_enums {
        out.push_str(&format!("#[morph]\npub enum {} {{\n", morph.name));
        for variant in &morph.variants {
            out.push_str(&format!("    {variant}({variant}),\n"));
        }
        out.push_str("}\n\n");
    }

    let mut model_args = vec![];
    if model.table_attr {
        model_args.push(format!("table = {:?}", model.table));
    }
    if let Some(connection) = &model.connection {
        model_args.push(format!("connection = {connection:?}"));
    }
    if let Some(morph) = &model.morph_name {
        model_args.push(format!("morph = {morph:?}"));
    }
    out.push_str(&attribute("model", &model_args));
    out.push_str(&format!("pub struct {} {{\n", model.name));

    for field in &model.fields {
        for line in field.comment.iter().flat_map(|c| c.lines()) {
            match line.trim() {
                "" => out.push_str("    ///\n"),
                line => out.push_str(&format!("    /// {line}\n")),
            }
        }
        if field.is_key && field.ident != "id" {
            out.push_str("    #[key]\n");
        }
        if field.rename {
            out.push_str(&format!("    #[column({:?})]\n", field.column));
        }
        if field.default {
            out.push_str("    #[default]\n");
        }
        if field.serde_skip {
            out.push_str("    #[serde(skip)]\n");
        }
        out.push_str(&format!("    pub {}: {},\n", field.ident, optional(&field.ty, field.nullable)));
    }

    if !model.relations.is_empty() {
        out.push('\n');
    }
    for relation in &model.relations {
        let args: Vec<String> = match &relation.morph_source {
            Some(source) => vec![source.clone()],
            None => relation.args.iter().map(|(k, v)| format!("{k} = {v:?}")).collect(),
        };
        out.push_str(&format!("    {}", attribute(relation.kind.attr(), &args)));
        let target = optional(&relation.target, relation.optional);
        out.push_str(&format!("    pub {}: {}<{target}>,\n", relation.name, wrapper(relation.kind)));
    }
    out.push_str("}\n");

    if let Some(fields) = &model.factory {
        let name = &model.name;
        let fake = if fields.iter().any(|f| f.expr.contains("fake.")) { "fake" } else { "_fake" };
        out.push_str(&format!(
            "\n#[factory({name})]\npub struct {name}Factory;\n\nimpl {name}Factory {{\n    fn definition({fake}: &mut Faker) -> impl IntoCreate<{name}> {{\n        create!({name} {{"
        ));
        if !fields.is_empty() {
            out.push('\n');
            for field in fields {
                if let Some(note) = &field.note {
                    out.push_str(&format!("            // {note}\n"));
                }
                out.push_str(&format!("            {}: {},\n", field.ident, field.expr));
            }
            out.push_str("        ");
        }
        out.push_str("})\n    }\n}\n");
    }

    out
}

/// The `mod.rs` lines that declare and export the model (and its factory).
pub fn mod_lines(model: &Model) -> String {
    let stem = crate::naming::module_ident(&model.stem);
    match model.factory {
        Some(_) => format!("mod {stem};\npub use {stem}::{{{0}, {0}Factory}};", model.name),
        None => format!("mod {stem};\npub use {stem}::{};", model.name),
    }
}

fn attribute(name: &str, args: &[String]) -> String {
    if args.is_empty() { format!("#[{name}]\n") } else { format!("#[{name}({})]\n", args.join(", ")) }
}

fn optional(ty: &str, nullable: bool) -> String {
    if nullable { format!("Option<{ty}>") } else { ty.to_owned() }
}

fn wrapper(kind: RelationKind) -> &'static str {
    match kind {
        RelationKind::BelongsTo => "BelongsTo",
        RelationKind::HasMany => "HasMany",
        RelationKind::BelongsToMany => "BelongsToMany",
        RelationKind::MorphTo => "MorphTo",
        RelationKind::MorphMany => "MorphMany",
    }
}

/// `use` lines: `laravel::model` items, field-type imports, then the other models.
fn imports(model: &Model) -> String {
    let mut items = BTreeSet::from(["model"]);
    for relation in &model.relations {
        items.insert(wrapper(relation.kind));
    }
    if model.fields.iter().any(|f| f.ty.starts_with("MorphType<")) {
        items.insert("MorphType");
    }
    if !model.morph_enums.is_empty() {
        items.insert("morph");
    }
    if model.factory.is_some() {
        items.extend(["Faker", "IntoCreate", "create", "factory"]);
    }
    let items: Vec<&str> = items.into_iter().collect();
    let mut lines = BTreeSet::new();
    lines.insert(match items.as_slice() {
        [one] => format!("use laravel::model::{one};"),
        many => format!("use laravel::model::{{{}}};", many.join(", ")),
    });
    for field in &model.fields {
        if let Some(path) = import_for(&field.ty) {
            lines.insert(format!("use {path};"));
        }
    }
    if model.factory.iter().flatten().any(|f| f.expr.contains(".days()")) {
        lines.insert("use laravel::time::ToSpan;".to_owned());
    }

    let mut models: BTreeSet<&str> = model.relations.iter().filter(|r| r.kind != RelationKind::MorphTo).map(|r| r.target.as_str()).collect();
    models.extend(model.morph_enums.iter().flat_map(|e| e.variants.iter().map(String::as_str)));
    models.remove(model.name.as_str());

    let mut out: String = lines.into_iter().map(|l| l + "\n").collect();
    match models.len() {
        0 => {}
        1 => out.push_str(&format!("\nuse super::{};\n", models.first().unwrap())),
        _ => out.push_str(&format!("\nuse super::{{{}}};\n", models.into_iter().collect::<Vec<_>>().join(", "))),
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::Config;
    use crate::factory::add_factories;
    use crate::model::build;
    use crate::model::fixtures::tables;
    use crate::relations::add_relations;
    use crate::types::Driver;

    fn models(config: &Config, relations: bool) -> Vec<Model> {
        let tables = tables();
        let mut notes = vec![];
        let mut models = build(Driver::Sqlite, &tables, config, None, &mut notes);
        if relations {
            add_relations(&mut models, &tables, config, &HashSet::new(), &Default::default(), &mut notes);
            add_factories(&mut models, config, &HashSet::new());
        }
        models
    }
    fn file(models: &[Model], name: &str) -> String {
        model_file(models.iter().find(|m| m.name == name).unwrap())
    }

    #[test]
    fn renders_minimal_model() {
        let expected = format!(
            "{}\nuse laravel::model::model;\n\n#[model(table = \"tags\")]\npub struct Tag {{\n    pub id: i64,\n    pub name: String,\n}}\n",
            crate::write::MARKER
        );
        assert_eq!(file(&models(&Config::default(), false), "Tag"), expected);
    }

    #[test]
    fn renders_key_column_default_skip() {
        let mut config = Config::default();
        config.column_types.insert("documents.uuid".into(), "Uuid".into());
        let models = models(&config, false);
        let document = file(&models, "Document");
        assert!(document.contains("    #[key]\n    pub uuid: Uuid,\n"), "{document}");
        assert!(document.contains("    #[column(\"query\")]\n    pub query_: Option<String>,\n"), "{document}");
        assert!(document.contains("use laravel::str::Uuid;\n"), "{document}");
        assert!(file(&models, "Post").contains("    #[default]\n    pub votes: i64,\n"));
        assert!(file(&models, "User").contains("    #[serde(skip)]\n    pub password: PasswordHash,\n"));
    }

    #[test]
    fn renders_relations_and_factory() {
        let mut config = Config::default();
        config.exclude_factories.clear();
        config.morphs.insert("posts".into(), "commentable".into());
        let models = models(&config, true);
        let post = file(&models, "Post");
        for part in [
            "use laravel::model::{BelongsTo, BelongsToMany, Faker, HasMany, IntoCreate, MorphMany, create, factory, model};\n",
            "use super::{Comment, Tag, User};\n",
            "    #[belongs_to]\n    pub author: BelongsTo<User>,\n",
            "    #[belongs_to]\n    pub editor: BelongsTo<Option<User>>,\n",
            "    #[has_many(foreign_key = \"parent_id\")]\n    pub posts: HasMany<Post>,\n",
            "    #[morph_many(Comment::commentable)]\n    pub comments: MorphMany<Comment>,\n",
            "#[factory(Post)]\npub struct PostFactory;\n\nimpl PostFactory {\n    fn definition(fake: &mut Faker) -> impl IntoCreate<Post> {\n        create!(Post {\n            author: User::factory(),\n",
            "            // shortcut: may violate the foreign key, set it in your seeder\n            parent_id: fake.number(1..=100),\n",
        ] {
            assert!(post.contains(part), "missing:\n{part}\nin:\n{post}");
        }
        let comment = file(&models, "Comment");
        assert!(comment.contains("#[morph]\npub enum Commentable {\n    Post(Post),\n}\n"), "{comment}");
        assert!(comment.contains("    pub commentable_type: MorphType<Commentable>,\n"), "{comment}");
        assert!(comment.contains("    #[morph_to]\n    pub commentable: MorphTo<Commentable>,\n"), "{comment}");
        assert!(comment.contains("use laravel::model::{Faker, IntoCreate, MorphTo, MorphType, create, factory, model, morph};\n"), "{comment}");
    }

    #[test]
    fn renders_empty_factory_on_one_line() {
        let mut config = Config::default();
        config.column_types.insert("documents.uuid".into(), "Uuid".into());
        let document = file(&models(&config, true), "Document");
        assert!(document.contains("    fn definition(_fake: &mut Faker) -> impl IntoCreate<Document> {\n        create!(Document {})\n    }\n"), "{document}");
    }

    #[test]
    fn mod_lines_escape_keyword_modules() {
        let tables = vec![crate::model::fixtures::table("types", vec![crate::model::fixtures::col("id", "INTEGER")], &["id"], vec![])];
        let models = build(Driver::Sqlite, &tables, &Config::default(), None, &mut vec![]);
        assert_eq!(models[0].stem, "type");
        assert_eq!(mod_lines(&models[0]), "mod r#type;\npub use r#type::Type;");
    }

    #[test]
    fn mod_lines_export_the_factory() {
        let mut config = Config::default();
        config.exclude_factories.clear();
        let models = models(&config, true);
        let post = models.iter().find(|m| m.name == "Post").unwrap();
        assert_eq!(mod_lines(post), "mod post;\npub use post::{Post, PostFactory};");
        let plain = crate::model::Model { factory: None, ..post.clone() };
        assert_eq!(mod_lines(&plain), "mod post;\npub use post::Post;");
    }
}
