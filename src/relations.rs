//! Relationship detection, ported from the PHP package's `getTables`: belongs_to per foreign key,
//! its has_many inverse, belongs_to_many through any table with foreign keys to two other tables,
//! and morph_to / morph_many from `<name>_type` + `<name>_id` columns and the `morphs` config.

use std::collections::{HashMap, HashSet};

use laravel::str::Str;

use crate::Config;
use crate::model::{Model, MorphEnum, Relation, RelationKind};
use crate::naming;
use crate::schema::TableSchema;

/// A single-column foreign key whose relationship isn't excluded. Attribute arguments name
/// fields, so the `_ident`s are the columns' field names.
struct Link<'a> {
    table: &'a str,
    local: &'a str,
    local_ident: String,
    foreign_table: &'a str,
    foreign_column: &'a str,
    foreign_ident: String,
    nullable: bool,
}

/// Adds relationships to `models`. `hand_owned` names models whose file the user owns: they are
/// valid targets, and relationships they would get are reported in `notes` instead. `key_types`
/// holds the key field types read from hand-owned files.
///
/// A belongs_to's foreign-key field takes its target's key type (unless `column_types` sets it),
/// since the framework only accepts a foreign key of exactly the key's type.
pub fn add_relations(
    models: &mut [Model],
    tables: &[TableSchema],
    config: &Config,
    hand_owned: &HashSet<String>,
    key_types: &HashMap<String, String>,
    notes: &mut Vec<String>,
) {
    let model_of = |table: &str| naming::model_name(table, &config.table_prefix);
    let known: HashSet<String> = models.iter().map(|m| m.name.clone()).chain(hand_owned.iter().cloned()).collect();
    let key_of = |table: &str| tables.iter().find(|t| t.name == table).and_then(|t| t.primary_key.first()).map(String::as_str);
    let allowed = |from: &str, to: &str| config.exclude_relationships.get(from).is_none_or(|tables| !tables.iter().any(|t| t == to));

    let links: Vec<Link> = tables
        .iter()
        .flat_map(|t| t.foreign_keys.iter().map(move |fk| (t, fk)))
        .filter(|(t, fk)| fk.columns.len() == 1 && fk.foreign_columns.len() == 1 && allowed(&t.name, &fk.foreign_table))
        .map(|(t, fk)| Link {
            table: &t.name,
            local: &fk.columns[0],
            local_ident: naming::field_ident(&fk.columns[0]).0,
            foreign_table: &fk.foreign_table,
            foreign_column: &fk.foreign_columns[0],
            foreign_ident: naming::field_ident(&fk.foreign_columns[0]).0,
            nullable: t.columns.iter().any(|c| c.name == fk.columns[0] && c.nullable),
        })
        .collect();

    let mut pending: Vec<(String, Relation)> = vec![];
    let relation = |kind, name: String, target: String, optional, args| Relation { kind, name, target, optional, args, morph_source: None };

    // belongs_to
    let mut retype = vec![];
    for link in &links {
        let (owner, target) = (model_of(link.table), model_of(link.foreign_table));
        let name = naming::relation_ident(&naming::belongs_to_name(&link.local_ident, &link.foreign_ident, link.foreign_table));
        if !known.contains(&owner) {
            continue;
        }
        if !known.contains(&target) {
            notes.push(format!("Skipped {owner}.{name}: {target} has no model."));
            continue;
        }
        if models.iter().find(|m| m.name == owner).is_some_and(|m| !m.fields.iter().any(|f| f.column == link.local)) {
            notes.push(format!("Skipped {owner}.{name}: its column {} is excluded.", link.local));
            continue;
        }
        let mut args = vec![];
        // The framework derives the default key from the field name without `r#`.
        if link.local_ident != format!("{}_id", name.trim_start_matches("r#")) {
            args.push(("foreign_key", link.local_ident.clone()));
        }
        let references_key = key_of(link.foreign_table) == Some(link.foreign_column);
        if !references_key {
            args.push(("owner_key", link.foreign_ident.clone()));
        }
        // The foreign key's type must equal the referenced field's type exactly.
        let target_model = models.iter().find(|m| m.name == target);
        let referenced_type = if references_key {
            key_type(models, key_types, &target)
        } else {
            target_model.and_then(|m| m.fields.iter().find(|f| f.column == link.foreign_column)).map(|f| f.ty.clone())
        };
        if let Some(ty) = referenced_type.filter(|_| !config.column_types.contains_key(&format!("{}.{}", link.table, link.local))) {
            retype.push((owner.clone(), link.local, ty));
        }
        pending.push((owner, relation(RelationKind::BelongsTo, name, target, link.nullable, args)));
    }
    for (owner, column, ty) in retype {
        if let Some(field) = models.iter_mut().find(|m| m.name == owner).and_then(|m| m.fields.iter_mut().find(|f| f.column == column)) {
            field.ty = ty;
        }
    }

    // has_many, the inverse of each belongs_to
    let inverses: Vec<(&Link, String, String)> = links
        .iter()
        .map(|l| (l, model_of(l.foreign_table), model_of(l.table)))
        .filter(|(_, owner, child)| known.contains(owner) && known.contains(child))
        // A child whose foreign-key column is excluded has no field for the relationship to use.
        .filter(|(l, _, child)| models.iter().find(|m| m.name == *child).is_none_or(|m| m.fields.iter().any(|f| f.column == l.local)))
        .collect();
    for (link, owner, child) in &inverses {
        let collides = inverses.iter().filter(|(_, o, c)| o == owner && c == child).count() > 1;
        let parent_key = key_of(link.foreign_table).unwrap_or("id");
        let name = if collides {
            naming::has_many_collision_name(child, &link.local_ident, &naming::field_ident(parent_key).0)
        } else {
            naming::has_many_name(child)
        };
        let mut args = vec![];
        if link.local_ident != format!("{}_id", owner.snake()) {
            args.push(("foreign_key", link.local_ident.clone()));
        }
        if parent_key != link.foreign_column {
            args.push(("local_key", link.foreign_ident.clone()));
        }
        pending.push((owner.clone(), relation(RelationKind::HasMany, name, child.clone(), false, args)));
    }

    // belongs_to_many through every table with foreign keys to two different tables
    let mut seen = HashSet::new();
    for pivot in tables {
        let own: Vec<&Link> = links.iter().filter(|l| l.table == pivot.name).collect();
        for a in &own {
            for b in &own {
                // The framework joins on both models' keys, so both pivot columns must reference them.
                let references_keys = key_of(a.foreign_table) == Some(a.foreign_column) && key_of(b.foreign_table) == Some(b.foreign_column);
                if a.foreign_table == b.foreign_table || !references_keys {
                    continue;
                }
                let (owner, target) = (model_of(a.foreign_table), model_of(b.foreign_table));
                if !known.contains(&owner) || !known.contains(&target) || !seen.insert((owner.clone(), pivot.name.clone(), target.clone())) {
                    continue;
                }
                let name = naming::belongs_to_many_name(a.foreign_table, b.foreign_table, &pivot.name);
                let args = vec![("table", pivot.name.clone()), ("foreign_join_key", a.local.to_owned()), ("related_join_key", b.local.to_owned())];
                pending.push((owner, relation(RelationKind::BelongsToMany, name, target, false, args)));
            }
        }
    }

    // morph_to on the child, morph_many on each parent listed in `morphs`
    for table in tables {
        let Some(index) = models.iter().position(|m| m.table == table.name) else { continue };
        for column in &table.columns {
            let Some(morph) = column.name.strip_suffix("_type").filter(|m| !m.is_empty()) else { continue };
            if !table.columns.iter().any(|c| c.name == format!("{morph}_id")) {
                continue;
            }
            let parents: Vec<String> = tables
                .iter()
                .filter(|p| config.morphs.get(&p.name).is_some_and(|m| m == morph))
                .map(|p| model_of(&p.name))
                .filter(|p| known.contains(p))
                .collect();
            if parents.is_empty() {
                continue;
            }
            // Every parent must share the key type the `_id` column holds.
            let mut parent_keys: Vec<String> = parents.iter().filter_map(|p| key_type(models, key_types, p)).collect();
            parent_keys.sort();
            parent_keys.dedup();
            let child_name = models[index].name.clone();
            if parent_keys.len() > 1 {
                notes.push(format!("Skipped {child_name}.{morph}: its parents have different key types ({}).", parent_keys.join(", ")));
                continue;
            }
            let id_column = format!("{morph}_id");
            let child = &mut models[index];
            if !child.fields.iter().any(|f| f.column == id_column) {
                continue;
            }
            let Some(type_field) = child.fields.iter_mut().find(|f| f.column == column.name) else { continue };
            let enum_name = morph.studly();
            type_field.ty = format!("MorphType<{enum_name}>");
            let retype_id = !config.column_types.contains_key(&format!("{}.{id_column}", table.name));
            if let (Some(key), true) = (parent_keys.first(), retype_id) {
                child.fields.iter_mut().filter(|f| f.column == id_column).for_each(|f| f.ty = key.clone());
            }
            child.morph_enums.push(MorphEnum { name: enum_name.clone(), variants: parents.clone() });
            pending.push((child_name.clone(), relation(RelationKind::MorphTo, morph.to_owned(), enum_name, column.nullable, vec![])));
            for parent in parents {
                let mut many = relation(RelationKind::MorphMany, naming::has_many_name(&child_name), child_name.clone(), false, vec![]);
                many.morph_source = Some(format!("{child_name}::{}", naming::relation_ident(morph)));
                pending.push((parent, many));
            }
        }
    }

    for (owner, mut relation) in pending {
        relation.name = naming::relation_ident(&relation.name);
        match models.iter_mut().find(|m| m.name == owner) {
            Some(model) => {
                let taken = model.fields.iter().any(|f| f.ident == relation.name) || model.relations.iter().any(|r| r.name == relation.name);
                if taken {
                    notes.push(format!("Skipped {owner}.{}: the name is already taken.", relation.name));
                } else {
                    model.relations.push(relation);
                }
            }
            None if hand_owned.contains(&owner) => notes.push(format!("{owner} would get {} {}", relation.kind.attr(), relation.name)),
            None => {}
        }
    }
    for model in models.iter_mut() {
        model.relations.sort_by_key(|r| r.kind);
    }
}

/// The key field type of a generated model, or of a hand-owned one as read from its file.
fn key_type(models: &[Model], key_types: &HashMap<String, String>, name: &str) -> Option<String> {
    models
        .iter()
        .find(|m| m.name == name)
        .and_then(|m| m.fields.iter().find(|f| f.is_key))
        .map(|f| f.ty.clone())
        .or_else(|| key_types.get(name).cloned())
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;
    use crate::model::fixtures::tables;
    use crate::model::{MorphEnum, Relation, RelationKind::*, build};
    use crate::schema::TableSchema;
    use crate::types::Driver;

    fn morph_config() -> Config {
        let mut config = Config::default();
        config.morphs.insert("posts".into(), "commentable".into());
        config.morphs.insert("videos".into(), "commentable".into());
        config
    }
    fn run(config: &Config, hand_owned: &[&str]) -> (Vec<Model>, Vec<String>) {
        run_with_keys(config, hand_owned, &HashMap::new())
    }
    fn run_with_keys(config: &Config, hand_owned: &[&str], key_types: &HashMap<String, String>) -> (Vec<Model>, Vec<String>) {
        let tables = tables();
        let mut notes = vec![];
        let mut models = build(Driver::Sqlite, &tables, config, None, &mut notes);
        let hand_owned: HashSet<String> = hand_owned.iter().map(|s| s.to_string()).collect();
        add_relations(&mut models, &tables, config, &hand_owned, key_types, &mut notes);
        (models, notes)
    }
    fn model<'a>(models: &'a [Model], name: &str) -> &'a Model {
        models.iter().find(|m| m.name == name).unwrap()
    }
    fn rel<'a>(models: &'a [Model], owner: &str, name: &str) -> &'a Relation {
        let m = model(models, owner);
        m.relations.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{owner}.{name} missing: {:?}", m.relations))
    }
    fn has(models: &[Model], owner: &str, name: &str) -> bool {
        model(models, owner).relations.iter().any(|r| r.name == name)
    }
    fn args(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        pairs.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    #[test]
    fn belongs_to_defaults_and_optional() {
        let (m, _) = run(&morph_config(), &[]);
        let author = rel(&m, "Post", "author");
        assert_eq!((author.kind, author.target.as_str(), author.optional), (BelongsTo, "User", false));
        assert!(author.args.is_empty());
        assert!(rel(&m, "Post", "editor").optional);
        let parent = rel(&m, "Post", "parent");
        assert_eq!((parent.target.as_str(), parent.args.is_empty()), ("Post", true));
    }

    #[test]
    fn has_many_collision_names() {
        let (m, _) = run(&morph_config(), &[]);
        let author = rel(&m, "User", "posts_as_author");
        assert_eq!((author.kind, author.target.as_str()), (HasMany, "Post"));
        assert_eq!(author.args, args(&[("foreign_key", "author_id")]));
        assert_eq!(rel(&m, "User", "posts_as_editor").args, args(&[("foreign_key", "editor_id")]));
        assert_eq!(rel(&m, "Post", "posts").args, args(&[("foreign_key", "parent_id")]));
    }

    #[test]
    fn belongs_to_many_uses_pivot_fk_columns() {
        let (m, _) = run(&morph_config(), &[]);
        let tags = rel(&m, "Post", "tags");
        assert_eq!((tags.kind, tags.target.as_str()), (BelongsToMany, "Tag"));
        assert_eq!(tags.args, args(&[("table", "post_tag"), ("foreign_join_key", "post_id"), ("related_join_key", "tag_id")]));
        assert_eq!(rel(&m, "Tag", "posts").args, args(&[("table", "post_tag"), ("foreign_join_key", "tag_id"), ("related_join_key", "post_id")]));
    }

    #[test]
    fn morphs() {
        let (m, _) = run(&morph_config(), &[]);
        let comment = model(&m, "Comment");
        assert_eq!(comment.morph_enums, [MorphEnum { name: "Commentable".into(), variants: vec!["Post".into(), "Video".into()] }]);
        assert_eq!(comment.fields.iter().find(|f| f.column == "commentable_type").unwrap().ty, "MorphType<Commentable>");
        let to = rel(&m, "Comment", "commentable");
        assert_eq!((to.kind, to.target.as_str(), to.optional), (MorphTo, "Commentable", false));
        for parent in ["Post", "Video"] {
            let many = rel(&m, parent, "comments");
            assert_eq!((many.kind, many.target.as_str()), (MorphMany, "Comment"));
            assert_eq!(many.morph_source.as_deref(), Some("Comment::commentable"));
        }
    }

    #[test]
    fn morph_without_parents_stays_plain() {
        let (m, _) = run(&Config::default(), &[]);
        let comment = model(&m, "Comment");
        assert_eq!(comment.fields.iter().find(|f| f.column == "commentable_type").unwrap().ty, "String");
        assert!(comment.relations.is_empty() && comment.morph_enums.is_empty());
    }

    #[test]
    fn exclude_relationships_respected() {
        let mut config = morph_config();
        config.exclude_relationships.insert("posts".into(), vec!["users".into()]);
        let (m, _) = run(&config, &[]);
        assert!(!has(&m, "Post", "author") && !has(&m, "Post", "editor"));
        assert!(!model(&m, "User").relations.iter().any(|r| r.kind == HasMany));
        assert!(has(&m, "Post", "parent"));
    }

    #[test]
    fn missing_target_skipped() {
        let mut config = morph_config();
        config.except.push("users".into());
        let (m, notes) = run(&config, &[]);
        assert!(!has(&m, "Post", "author"));
        assert!(notes.iter().any(|n| n.contains("Post.author")), "{notes:?}");
    }

    #[test]
    fn hand_owned_target_ok() {
        let mut config = morph_config();
        config.except.push("users".into());
        let (m, notes) = run(&config, &["User"]);
        assert_eq!(rel(&m, "Post", "author").target, "User");
        assert!(notes.iter().any(|n| n == "User would get has_many posts_as_author"), "{notes:?}");
    }

    #[test]
    fn fk_takes_hand_owned_key_type() {
        let mut config = morph_config();
        config.except.push("users".into());
        let key_types = HashMap::from([("User".to_string(), "u64".to_string())]);
        let (m, _) = run_with_keys(&config, &["User"], &key_types);
        let post = model(&m, "Post");
        let ty = |column: &str| post.fields.iter().find(|f| f.column == column).unwrap().ty.clone();
        assert_eq!((ty("author_id"), ty("editor_id"), ty("parent_id")), ("u64".into(), "u64".into(), "i64".into()));
    }

    #[test]
    fn fk_takes_generated_key_type_unless_overridden() {
        let mut tables = tables();
        let documents = tables.iter().position(|t| t.name == "documents").unwrap();
        tables[documents].columns.push(crate::model::fixtures::col("owner_id", "INTEGER"));
        let posts = tables.iter().position(|t| t.name == "posts").unwrap();
        tables[posts].columns.push(crate::model::fixtures::null("document_uuid", "VARCHAR(36)"));
        tables[posts].foreign_keys.push(crate::schema::ForeignKeySchema {
            columns: vec!["document_uuid".into()],
            foreign_table: "documents".into(),
            foreign_columns: vec!["uuid".into()],
        });
        let mut config = morph_config();
        config.column_types.insert("documents.uuid".into(), "Uuid".into());
        let mut notes = vec![];
        let mut models = build(Driver::Sqlite, &tables, &config, None, &mut notes);
        add_relations(&mut models, &tables, &config, &HashSet::new(), &HashMap::new(), &mut notes);
        let post = model(&models, "Post");
        assert_eq!(post.fields.iter().find(|f| f.column == "document_uuid").unwrap().ty, "Uuid");

        config.column_types.insert("posts.document_uuid".into(), "String".into());
        let mut models = build(Driver::Sqlite, &tables, &config, None, &mut notes);
        add_relations(&mut models, &tables, &config, &HashSet::new(), &HashMap::new(), &mut notes);
        assert_eq!(model(&models, "Post").fields.iter().find(|f| f.column == "document_uuid").unwrap().ty, "String");
    }

    fn run_tables(tables: &[TableSchema], config: &Config, hand_owned: &[&str], key_types: &HashMap<String, String>) -> (Vec<Model>, Vec<String>) {
        let mut notes = vec![];
        let mut models = build(Driver::Sqlite, tables, config, None, &mut notes);
        let hand_owned: HashSet<String> = hand_owned.iter().map(|s| s.to_string()).collect();
        add_relations(&mut models, tables, config, &hand_owned, key_types, &mut notes);
        (models, notes)
    }
    fn ty(models: &[Model], owner: &str, column: &str) -> String {
        model(models, owner).fields.iter().find(|f| f.column == column).unwrap().ty.clone()
    }
    fn with_fk(tables: &mut [TableSchema], table: &str, column: crate::schema::ColumnSchema, foreign: (&str, &str)) {
        let t = tables.iter_mut().find(|t| t.name == table).unwrap();
        t.foreign_keys.push(crate::schema::ForeignKeySchema {
            columns: vec![column.name.clone()],
            foreign_table: foreign.0.into(),
            foreign_columns: vec![foreign.1.into()],
        });
        t.columns.push(column);
    }

    #[test]
    fn fk_to_non_key_column_keeps_its_type() {
        use crate::model::fixtures::{col, table};
        let mut tables = tables();
        tables.push(table("countries", vec![col("id", "INTEGER"), col("code", "VARCHAR(2)")], &["id"], vec![]));
        with_fk(&mut tables, "posts", col("country_code", "VARCHAR(2)"), ("countries", "code"));
        let (m, _) = run_tables(&tables, &morph_config(), &[], &HashMap::new());
        assert_eq!(ty(&m, "Post", "country_code"), "String");
        assert_eq!(rel(&m, "Post", "country").args, args(&[("foreign_key", "country_code"), ("owner_key", "code")]));
        assert_eq!(rel(&m, "Country", "posts").args, args(&[("foreign_key", "country_code"), ("local_key", "code")]));
    }

    #[test]
    fn belongs_to_many_needs_key_references() {
        use crate::model::fixtures::{col, table};
        let mut tables = tables();
        tables.push(table("countries", vec![col("id", "INTEGER"), col("code", "VARCHAR(2)")], &["id"], vec![]));
        with_fk(&mut tables, "posts", col("country_code", "VARCHAR(2)"), ("countries", "code"));
        let (m, _) = run_tables(&tables, &morph_config(), &[], &HashMap::new());
        // The framework joins a many-to-many on both models' keys, so a pivot column pointing at
        // `countries.code` can't be one.
        assert!(!model(&m, "Post").relations.iter().any(|r| r.kind == BelongsToMany && r.target == "Country"));
        assert!(!model(&m, "Country").relations.iter().any(|r| r.kind == BelongsToMany));
        assert!(has(&m, "Post", "tags"));
    }

    #[test]
    fn relation_args_use_field_idents() {
        use crate::model::fixtures::col;
        let mut tables = tables();
        with_fk(&mut tables, "videos", col("uploaderId", "INTEGER"), ("users", "id"));
        let (m, _) = run_tables(&tables, &morph_config(), &[], &HashMap::new());
        let uploader = rel(&m, "Video", "uploader");
        assert!(uploader.args.is_empty(), "{:?}", uploader.args);
        assert_eq!(rel(&m, "User", "videos").args, args(&[("foreign_key", "uploader_id")]));
    }

    #[test]
    fn morph_id_takes_parents_key_type() {
        let mut config = Config::default();
        config.except.push("users".into());
        config.morphs.insert("users".into(), "commentable".into());
        let key_types = HashMap::from([("User".to_string(), "u64".to_string())]);
        let (m, _) = run_tables(&tables(), &config, &["User"], &key_types);
        assert_eq!(ty(&m, "Comment", "commentable_id"), "u64");
        assert_eq!(rel(&m, "Comment", "commentable").target, "Commentable");
    }

    #[test]
    fn morph_with_mixed_parent_key_types_is_skipped() {
        let mut config = morph_config();
        config.except.push("users".into());
        config.morphs.insert("users".into(), "commentable".into());
        let key_types = HashMap::from([("User".to_string(), "u64".to_string())]);
        let (m, notes) = run_tables(&tables(), &config, &["User"], &key_types);
        assert!(!has(&m, "Comment", "commentable"));
        assert_eq!(ty(&m, "Comment", "commentable_type"), "String");
        assert!(!has(&m, "Post", "comments"));
        assert!(notes.iter().any(|n| n.contains("Comment.commentable") && n.contains("key types")), "{notes:?}");
    }

    #[test]
    fn has_many_skipped_when_child_fk_excluded() {
        let mut config = morph_config();
        config.exclude_columns.push("editor_id".into());
        let (m, _) = run(&config, &[]);
        assert!(!has(&m, "Post", "editor") && !has(&m, "User", "posts_as_editor"));
        assert_eq!(rel(&m, "User", "posts").args, args(&[("foreign_key", "author_id")]));
    }

    #[test]
    fn keyword_relation_names() {
        use crate::model::fixtures::{col, null, table};
        let mut tables = tables();
        tables.push(table("types", vec![col("id", "INTEGER")], &["id"], vec![]));
        tables.push(table("queries", vec![col("id", "INTEGER")], &["id"], vec![]));
        with_fk(&mut tables, "posts", null("type_id", "INTEGER"), ("types", "id"));
        with_fk(&mut tables, "posts", null("query_id", "INTEGER"), ("queries", "id"));
        let (m, _) = run_tables(&tables, &morph_config(), &[], &HashMap::new());
        assert!(rel(&m, "Post", "r#type").args.is_empty());
        assert_eq!(rel(&m, "Post", "query_").args, args(&[("foreign_key", "query_id")]));
    }

    #[test]
    fn relations_sorted_by_kind() {
        let (m, _) = run(&morph_config(), &[]);
        let kinds: Vec<_> = model(&m, "Post").relations.iter().map(|r| r.kind).collect();
        assert!(kinds.is_sorted(), "{kinds:?}");
        assert_eq!(kinds.first(), Some(&BelongsTo));
        assert_eq!(kinds.last(), Some(&MorphMany));
    }
}
