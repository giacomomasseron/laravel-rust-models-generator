//! Model, file, field and relationship names. The rules follow the PHP package, with two of its
//! bugs fixed: only a column's suffix is stripped, and pivots are compared using singular names.

use laravel::str::Str;

/// Names `#[model]` generates as methods, so a field can't use them. Copied from
/// `laravel-rust-model-macros` 0.1.5, `src/model.rs` (`GENERATED`).
const RESERVED: &[&str] = &[
    "query", "all", "find", "find_or_fail", "find_many", "first_where", "create", "destroy",
    "first_or_create", "update_or_create", "insert", "upsert", "update", "increment", "decrement",
    "delete", "fresh", "refresh", "is", "is_not", "load", "load_missing", "load_count",
    "load_exists", "load_sum", "load_max", "load_min", "load_avg", "without_relations",
    "replicate", "delete_quietly", "fill", "quietly", "factory",
];

/// Rust keywords (strict and reserved, 2024 edition).
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
    "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
];

/// `blog_posts` -> `BlogPost`, after removing `prefix`.
pub fn model_name(table: &str, prefix: &str) -> String {
    let table = table.strip_prefix(prefix).unwrap_or(table);
    table.singular().studly()
}

/// `BlogPost` -> `blog_post`, the model's file and module name.
pub fn file_stem(model: &str) -> String {
    model.snake()
}

/// The field for a column, and whether it needs `#[column("..")]` because the name changed.
pub fn field_ident(column: &str) -> (String, bool) {
    let mut ident = if is_snake_ident(column) { column.to_owned() } else { column.snake() };
    ident = ident.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c.to_ascii_lowercase() } else { '_' }).collect();
    if ident.starts_with(|c: char| c.is_ascii_digit()) {
        ident.insert(0, '_');
    }
    if ident.is_empty() || ident == "_" || KEYWORDS.contains(&ident.as_str()) || RESERVED.contains(&ident.as_str()) {
        ident.push('_');
    }
    let renamed = ident != column;
    (ident, renamed)
}

fn is_snake_ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `rest` when `s` is `rest` + `_` + `suffix` with a non-empty `rest`.
fn strip_suffix<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    s.strip_suffix(suffix)?.strip_suffix('_').filter(|rest| !rest.is_empty())
}

/// `author_id` referencing `users.id` -> `author`; otherwise the singular referenced table.
pub fn belongs_to_name(local: &str, foreign_column: &str, foreign_table: &str) -> String {
    match strip_suffix(local, foreign_column) {
        Some(rest) => rest.to_owned(),
        None => foreign_table.singular().snake(),
    }
}

/// `Post` -> `posts`.
pub fn has_many_name(child_model: &str) -> String {
    child_model.snake().plural()
}

/// `Post` with foreign key `author_id` to the parent's `id` -> `posts_as_author`.
pub fn has_many_collision_name(child_model: &str, foreign_key: &str, parent_key: &str) -> String {
    let role = strip_suffix(foreign_key, parent_key).unwrap_or(foreign_key);
    format!("{}_as_{role}", has_many_name(child_model))
}

/// The many-to-many from `table` to `related_table` through `pivot`: `post_tag` gives `tags`.
pub fn belongs_to_many_name(table: &str, related_table: &str, pivot: &str) -> String {
    let (a, b) = (table.singular(), related_table.singular());
    let related = b.plural();
    if pivot == format!("{a}_{b}") || pivot == format!("{b}_{a}") {
        return related;
    }
    let rest = pivot.strip_prefix(&format!("{a}_")).filter(|r| !r.is_empty()).unwrap_or(pivot);
    format!("{rest}_{related}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models() {
        assert_eq!(model_name("blog_posts", ""), "BlogPost");
        assert_eq!(model_name("people", ""), "Person");
        assert_eq!(model_name("wp_posts", "wp_"), "Post");
        assert_eq!(file_stem("BlogPost"), "blog_post");
    }

    #[test]
    fn fields() {
        assert_eq!(field_ident("title"), ("title".into(), false));
        assert_eq!(field_ident("type"), ("type_".into(), true));
        assert_eq!(field_ident("query"), ("query_".into(), true));
        assert_eq!(field_ident("delete"), ("delete_".into(), true));
        assert_eq!(field_ident("FirstName"), ("first_name".into(), true));
    }

    #[test]
    fn belongs_to() {
        assert_eq!(belongs_to_name("author_id", "id", "users"), "author");
        assert_eq!(belongs_to_name("video_id", "id", "videos"), "video"); // PHP gave "veo"
        assert_eq!(belongs_to_name("provider_id", "id", "providers"), "provider");
        assert_eq!(belongs_to_name("user_email", "email", "users"), "user");
        assert_eq!(belongs_to_name("owner", "id", "users"), "user");
        assert_eq!(belongs_to_name("id", "id", "users"), "user");
    }

    #[test]
    fn has_many() {
        assert_eq!(has_many_name("Post"), "posts");
        assert_eq!(has_many_collision_name("Post", "author_id", "id"), "posts_as_author");
        assert_eq!(has_many_collision_name("Post", "video_id", "id"), "posts_as_video");
    }

    #[test]
    fn belongs_to_many() {
        assert_eq!(belongs_to_many_name("posts", "tags", "post_tag"), "tags"); // PHP gave "post_tag_tags"
        assert_eq!(belongs_to_many_name("tags", "posts", "post_tag"), "posts");
        assert_eq!(belongs_to_many_name("users", "roles", "user_role_grants"), "role_grants_roles");
        assert_eq!(belongs_to_many_name("users", "posts", "posts"), "posts_posts");
    }
}
