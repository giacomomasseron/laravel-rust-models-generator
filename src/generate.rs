//! Ties the steps together: tables in, a [`Plan`] of file writes and deletes out.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use regex::Regex;

use crate::Config;
use crate::schema::TableSchema;
use crate::types::Driver;
use crate::write::{FileState, Plan, is_generated, mod_rs, read};
use crate::{factory, model, naming, relations, render};

/// The PHP package's message, kept for its users.
pub const NO_TABLES: &str = "There are no tables and/or views in the connection you used. Please check the config file.";

/// The command's flags.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The resolved connection name, emitted as `#[model(connection = "..")]` when the config says so.
    pub connection: Option<String>,
    /// Only write this table's model.
    pub table: Option<String>,
    /// Write a factory below each model.
    pub factories: bool,
}

/// Everything to write and delete in `dir` (the models directory). Reads `dir`, never writes it.
pub fn plan(driver: Driver, tables: &[TableSchema], config: &Config, options: &Options, dir: &Path) -> Result<Plan, String> {
    // Lossy, so a hand-written file that isn't UTF-8 still counts as the user's.
    let read_file = |path: &Path| Ok::<_, String>(read(path)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()));
    let read = |stem: &str| read_file(&dir.join(format!("{stem}.rs")));
    let mut notes = vec![];

    // Models whose file has no marker belong to the user: never written, still valid targets.
    let mut hand_owned = HashSet::new();
    let mut hand_owned_factories = HashSet::new();
    let mut key_types = HashMap::new();
    for table in tables {
        let name = naming::model_name(&table.name, &config.table_prefix);
        if let Some(contents) = read(&naming::file_stem(&name))?.filter(|c| !is_generated(c)) {
            if contents.contains("#[factory(") {
                hand_owned_factories.insert(name.clone());
            }
            if let Some(ty) = table.primary_key.first().and_then(|key| field_type(&contents, &naming::field_ident(key).0)) {
                key_types.insert(name.clone(), ty);
            }
            hand_owned.insert(name);
        }
    }

    let mut models = model::build(driver, tables, config, options.connection.as_deref(), &mut notes);
    models.retain(|m| !hand_owned.contains(&m.name));
    relations::add_relations(&mut models, tables, config, &hand_owned, &key_types, &mut notes);
    if options.factories {
        factory::add_factories(&mut models, config, &hand_owned_factories);
    }

    let to_write: Vec<&model::Model> = models.iter().filter(|m| options.table.as_ref().is_none_or(|t| *t == m.table)).collect();
    if to_write.is_empty() {
        return Err(NO_TABLES.to_owned());
    }

    let mut deletes = vec![];
    if config.clean && options.table.is_none() {
        let current: HashSet<&str> = models.iter().map(|m| m.stem.as_str()).collect();
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let stale = path.extension().is_some_and(|e| e == "rs") && stem != "mod" && !current.contains(stem);
            if stale && read_file(&path)?.is_some_and(|c| is_generated(&c)) {
                deletes.push(path);
            }
        }
        deletes.sort();
    }

    let mut writes: Vec<_> = to_write.iter().map(|m| (dir.join(format!("{}.rs", m.stem)), render::model_file(m))).collect();
    let written: Vec<(String, String)> = to_write.iter().map(|m| (m.stem.clone(), render::mod_lines(m))).collect();
    // Every file was read above already, so a read error here can only be a race: treat it as the user's.
    let state = |stem: &str| match read(stem) {
        _ if deletes.iter().any(|d| d.file_stem().is_some_and(|s| s == stem)) => FileState::Missing,
        Ok(None) => FileState::Missing,
        Ok(Some(contents)) if is_generated(&contents) => FileState::Generated,
        Ok(Some(_)) | Err(_) => FileState::HandOwned,
    };
    let mod_path = dir.join("mod.rs");
    let existing = read_file(&mod_path)?;
    writes.push((mod_path, mod_rs(existing.as_deref(), &written, state)?));

    Ok(Plan { writes, deletes, notes })
}

/// The declared type of `pub <field>: <type>,` in a hand-written model.
///
/// shortcut: a line-based match, not a Rust parser; a key declared across lines is missed and
/// falls back to the database type (the compile check then reports any mismatch).
fn field_type(contents: &str, field: &str) -> Option<String> {
    let pattern = Regex::new(&format!(r"(?m)^\s*pub\s+{}\s*:\s*([^,\n]+),", regex::escape(field))).ok()?;
    pattern.captures(contents).map(|c| c[1].trim().to_owned())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::model::fixtures::tables;
    use crate::write::{MARKER, apply};

    /// A path under the system temp dir that doesn't exist yet.
    pub(crate) fn temp_path(tag: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("lmg-unit-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }
    fn options(table: Option<&str>) -> Options {
        Options { connection: None, table: table.map(String::from), factories: true }
    }
    fn paths(plan: &Plan) -> Vec<String> {
        let mut names: Vec<String> = plan.writes.iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
    fn content<'a>(plan: &'a Plan, file: &str) -> &'a str {
        &plan.writes.iter().find(|(p, _)| p.ends_with(file)).unwrap_or_else(|| panic!("{file} not written")).1
    }

    #[test]
    fn hand_owned_user_is_target_but_not_written() {
        let dir = temp_path("hand-owned");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("user.rs"), "#[model] pub struct User { pub id: i64 }").unwrap();
        let plan = plan(Driver::Sqlite, &tables(), &Config::default(), &options(None), &dir).unwrap();
        assert!(!paths(&plan).contains(&"user.rs".to_string()), "{:?}", paths(&plan));
        assert!(content(&plan, "post.rs").contains("BelongsTo<User>"));
        assert!(plan.notes.iter().any(|n| n.starts_with("User would get")), "{:?}", plan.notes);
        assert!(!content(&plan, "mod.rs").contains("mod user;"));
    }

    #[test]
    fn hand_owned_key_type_is_read_from_file() {
        let dir = temp_path("key-type");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("user.rs"), "#[model]\n#[derive(Authenticatable)]\npub struct User {\n    pub id: u64,\n    pub name: String,\n}\n").unwrap();
        let plan = plan(Driver::Sqlite, &tables(), &Config::default(), &options(None), &dir).unwrap();
        let post = content(&plan, "post.rs");
        assert!(post.contains("    pub author_id: u64,\n"), "{post}");
        assert!(post.contains("    pub editor_id: Option<u64>,\n"), "{post}");
        assert!(post.contains("    pub parent_id: i64,\n"), "{post}");
    }

    #[test]
    fn non_utf8_hand_written_file_is_not_overwritten() {
        let dir = temp_path("latin1");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("post.rs"), b"// caff\xe8\npub struct Post;\n").unwrap();
        let plan = plan(Driver::Sqlite, &tables(), &Config::default(), &options(None), &dir).unwrap();
        assert!(!paths(&plan).contains(&"post.rs".to_string()), "{:?}", paths(&plan));
    }

    #[test]
    fn unreadable_file_fails_closed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_path("locked");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("post.rs"), "mine").unwrap();
        fs::set_permissions(dir.join("post.rs"), fs::Permissions::from_mode(0o000)).unwrap();
        let result = plan(Driver::Sqlite, &tables(), &Config::default(), &options(None), &dir);
        fs::set_permissions(dir.join("post.rs"), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(result.unwrap_err().contains("post.rs"));
    }

    #[test]
    fn single_table_run_keeps_other_modules() {
        let dir = temp_path("single");
        apply(&plan(Driver::Sqlite, &tables(), &Config::default(), &options(None), &dir).unwrap(), || Ok(())).unwrap();
        let plan = plan(Driver::Sqlite, &tables(), &Config::default(), &options(Some("posts")), &dir).unwrap();
        assert_eq!(paths(&plan), ["mod.rs", "post.rs"]);
        assert!(plan.deletes.is_empty());
        assert!(content(&plan, "mod.rs").contains("mod tag;"));
    }

    #[test]
    fn no_tables_is_an_error_and_touches_nothing() {
        let dir = temp_path("empty");
        let mut config = Config::default();
        config.except = tables().into_iter().map(|t| t.name).collect();
        let result = plan(Driver::Sqlite, &tables(), &config, &options(None), &dir);
        assert_eq!(result.err().as_deref(), Some(NO_TABLES));
        assert_eq!(NO_TABLES, "There are no tables and/or views in the connection you used. Please check the config file.");
        assert!(!dir.exists());
    }

    #[test]
    fn unknown_table_is_an_error() {
        let dir = temp_path("unknown");
        assert_eq!(plan(Driver::Sqlite, &tables(), &Config::default(), &options(Some("nope")), &dir).err().as_deref(), Some(NO_TABLES));
    }

    #[test]
    fn clean_deletes_only_marked_stale() {
        let dir = temp_path("clean");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("old.rs"), format!("{MARKER}\npub struct Old;\n")).unwrap();
        fs::write(dir.join("mine.rs"), "pub struct Mine;\n").unwrap();
        let plan = plan(Driver::Sqlite, &tables(), &Config::default(), &options(None), &dir).unwrap();
        assert_eq!(plan.deletes, [dir.join("old.rs")]);
        assert!(!content(&plan, "mod.rs").contains("old"));

        let mut config = Config::default();
        config.clean = false;
        assert!(super::plan(Driver::Sqlite, &tables(), &config, &options(None), &dir).unwrap().deletes.is_empty());
    }
}
