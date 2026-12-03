//! `laravel laravel-models-generator:generate`

use laravel::config::Section;
use laravel::console::{Console, command};

use crate::generate::{Options, plan};
use crate::{Config, schema, write};

/// Generate models from existing database
#[command("laravel-models-generator:generate")]
pub async fn generate_models(
    /// The name of the connection
    #[arg(short = 'c', long)]
    connection: Option<String>,
    /// The name of the database (Postgres schema, or MySQL/MariaDB database)
    #[arg(short = 's', long)]
    schema: Option<String>,
    /// The name of the table
    #[arg(short = 't', long)]
    table: Option<String>,
    /// Generate a factory for each model
    #[arg(short = 'f', long)]
    factory: bool,
    config: Section<Config>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let default = laravel::db::manager().default_connection_name();
    let db = laravel::db::connection(connection.as_deref().unwrap_or(&default))?;
    let tables = schema::read(&db, schema.as_deref(), config.views).await?;

    let root = std::env::current_dir()?;
    let config = run_config(&config, connection.as_deref(), schema.as_deref());
    let options = Options { connection: pinned_connection(connection.as_deref(), &default), table: table.clone(), factories: factory };
    let plan = match plan(db.driver(), &tables, &config, &options, &root.join(&config.path)) {
        Ok(plan) => plan,
        Err(message) => {
            console.error(message);
            return Ok(1);
        }
    };
    for note in &plan.notes {
        console.warn(note.clone());
    }
    if let Err(errors) = write::apply(&plan, || write::cargo_check(&root)) {
        console.error(format!("The generated models don't compile, so nothing was changed.\n{errors}"));
        return Ok(1);
    }

    console.success(match table {
        Some(table) => format!("Check out your {table} model"),
        None => "Check out your models".to_owned(),
    });
    Ok(0)
}

/// The connection to pin models to with `#[model(connection = "..")]`: only one other than the
/// default, so models on the default connection keep following `db::using_connection` (tenancy,
/// tests).
fn pinned_connection(flag: Option<&str>, default: &str) -> Option<String> {
    flag.filter(|name| *name != default).map(String::from)
}

/// `clean` is off when `-c` or `-s` narrow the run: the other connection's or schema's models
/// share the directory and would look stale.
fn run_config(config: &Config, connection: Option<&str>, schema: Option<&str>) -> Config {
    let mut config = config.clone();
    if connection.is_some() || schema.is_some() {
        config.clean = false;
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_only_a_non_default_connection() {
        assert_eq!(pinned_connection(None, "sqlite"), None);
        assert_eq!(pinned_connection(Some("sqlite"), "sqlite"), None);
        assert_eq!(pinned_connection(Some("reporting"), "sqlite").as_deref(), Some("reporting"));
    }

    #[test]
    fn narrowed_runs_do_not_clean() {
        let config = Config::default();
        assert!(run_config(&config, None, None).clean);
        assert!(!run_config(&config, Some("reporting"), None).clean);
        assert!(!run_config(&config, None, Some("public")).clean);
    }
}
