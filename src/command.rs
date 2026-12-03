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
    let name = connection.unwrap_or_else(|| laravel::db::manager().default_connection_name());
    let db = laravel::db::connection(&name)?;
    let tables = schema::read(&db, schema.as_deref(), config.views).await?;

    let root = std::env::current_dir()?;
    let options = Options { connection: Some(name), table: table.clone(), factories: factory };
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
