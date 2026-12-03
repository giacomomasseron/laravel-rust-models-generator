//! Reads tables, columns, keys and foreign keys through the framework's schema inspector into
//! plain data, so everything after this step is synchronous and testable without a database.

use laravel::db::AnyConnection;

#[derive(Clone, Debug, PartialEq)]
pub struct TableSchema {
    pub name: String,
    pub is_view: bool,
    pub columns: Vec<ColumnSchema>,
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<ForeignKeySchema>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnSchema {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub default: Option<String>,
    pub auto_increment: bool,
    pub comment: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForeignKeySchema {
    pub columns: Vec<String>,
    pub foreign_table: String,
    pub foreign_columns: Vec<String>,
}

/// Reads every table (and view, when `views` is on) of the connection, in the order the database
/// lists them. `schema` keeps only that Postgres schema or MySQL/MariaDB database.
///
/// shortcut: the framework lists only the schemas in Postgres' search path and the current MySQL
/// database, so `-s` can only narrow those down; query `information_schema` directly if users need more.
pub async fn read(db: &AnyConnection, schema: Option<&str>, views: bool) -> laravel::Result<Vec<TableSchema>> {
    let qualify = |name: &str| schema.map_or_else(|| name.to_owned(), |s| format!("{s}.{name}"));
    let mut tables = Vec::new();

    for table in db.schema().tables().await? {
        if schema.is_some_and(|s| table.schema != s) || table.name.starts_with("sqlite_") {
            continue;
        }
        let name = qualify(&table.name);
        let primary_key = db
            .schema()
            .indexes(name.clone())
            .await?
            .into_iter()
            .find(|index| index.primary)
            .map(|index| index.columns)
            .unwrap_or_default();
        let foreign_keys = db
            .schema()
            .foreign_keys(name.clone())
            .await?
            .into_iter()
            .map(|fk| ForeignKeySchema {
                columns: fk.columns,
                foreign_table: fk.foreign_table,
                foreign_columns: fk.foreign_columns,
            })
            .collect();
        tables.push(TableSchema {
            name: table.name,
            is_view: false,
            columns: columns(db, name).await?,
            primary_key,
            foreign_keys,
        });
    }

    if views {
        for view in db.schema().views().await? {
            if schema.is_some_and(|s| view.schema != s) {
                continue;
            }
            let columns = columns(db, qualify(&view.name)).await?;
            tables.push(TableSchema { name: view.name, is_view: true, columns, primary_key: vec![], foreign_keys: vec![] });
        }
    }

    Ok(tables)
}

async fn columns(db: &AnyConnection, table: String) -> laravel::Result<Vec<ColumnSchema>> {
    Ok(db
        .schema()
        .columns(table)
        .await?
        .into_iter()
        .map(|c| ColumnSchema {
            name: c.name,
            type_name: c.type_name,
            nullable: c.nullable,
            default: c.default,
            auto_increment: c.auto_increment,
            comment: c.comment,
        })
        .collect())
}
