use std::collections::HashMap;

use laravel::config::Section;

/// The generator's settings. Override fields in your app's `with_config`:
/// `config.section_mut::<laravel_models_generator::Config>().morphs.insert("posts".into(), "imageable".into());`
#[derive(Debug, Clone, Section)]
pub struct Config {
    /// Where the models are written, relative to the app root.
    #[env("MODELS_GENERATOR_PATH", default = "src/models")]
    pub path: String,
    /// Delete generated (marked) model files whose table no longer exists. Never touches other files.
    #[section(default = true)]
    pub clean: bool,
    /// Also generate models for database views.
    pub views: bool,
    /// Always emit `#[model(table = "..")]`, even when it matches the convention.
    #[section(default = true)]
    pub table: bool,
    /// Emit `#[model(connection = "..")]`.
    #[section(default = true)]
    pub connection: bool,
    /// Turn column comments into `///` doc comments.
    #[section(default = true)]
    pub comments: bool,
    /// Removed from table names before naming the model.
    pub table_prefix: String,
    /// Tables that get no model.
    #[section(default = default_except())]
    pub except: Vec<String>,
    /// Columns left out of the model: an exact name, or a `/regex/flags` pattern.
    pub exclude_columns: Vec<String>,
    /// Tables that get no factory.
    #[section(default = default_exclude_factories())]
    pub exclude_factories: Vec<String>,
    /// `table => [related tables]` whose relationships are not generated.
    pub exclude_relationships: HashMap<String, Vec<String>>,
    /// `table => morph name`: the table is a parent of every `<name>_type`/`<name>_id` pair.
    pub morphs: HashMap<String, String>,
    /// `table => stored morph value`, for databases written by PHP Laravel (`App\Models\Post`).
    pub morph_names: HashMap<String, String>,
    /// `"table.column" => Rust type path` (`Uuid`, `Ulid`, `crate::enums::Plan`, ...).
    pub column_types: HashMap<String, String>,
}

fn default_except() -> Vec<String> {
    [
        // From the PHP package's defaults.
        "migrations",
        "failed_jobs",
        "password_resets",
        "personal_access_tokens",
        "password_reset_tokens",
        // Laravel Rust's own tables (docs: cache.md, queues.md, session.md, feature-flags.md, workflows.md).
        "cache",
        "cache_locks",
        "jobs",
        "job_batches",
        "sessions",
        "features",
        "workflow_runs",
        "workflow_steps",
        "workflow_waits",
        "workflow_resumes",
        "workflow_attributes",
    ]
    .map(String::from)
    .to_vec()
}

fn default_exclude_factories() -> Vec<String> {
    ["users", "jobs", "job_batches", "failed_jobs"].map(String::from).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_php_package() {
        let c = Config::default();
        assert_eq!(c.path, "src/models");
        assert!(c.clean && c.table && c.connection && c.comments && !c.views);
        assert_eq!(c.table_prefix, "");
        for t in ["migrations", "failed_jobs", "password_resets", "personal_access_tokens", "password_reset_tokens"] {
            assert!(c.except.contains(&t.to_string()), "{t}");
        }
        assert_eq!(c.exclude_factories, ["users", "jobs", "job_batches", "failed_jobs"]);
        assert!(c.morphs.is_empty() && c.column_types.is_empty() && c.morph_names.is_empty());
    }
}
