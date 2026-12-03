//! Native column type names, as each engine reports them, mapped to Laravel Rust field types.

pub use laravel::db::Driver;

/// The Rust type for a native column type, or `None` when it has no mapping.
///
/// Every integer is `i64`: a relationship needs the foreign key's type to match the key it
/// references exactly, and the framework reads narrower and unsigned integers into `i64`.
pub fn rust_type(driver: Driver, type_name: &str) -> Option<&'static str> {
    let full = type_name.trim().to_ascii_lowercase();
    if full.starts_with("tinyint(1)") {
        return Some("bool");
    }
    let word = full.split(['(', ' ']).next().unwrap_or_default();
    let mysql = matches!(driver, Driver::MySql | Driver::MariaDb);
    Some(match word {
        "bool" | "boolean" => "bool",
        "tinyint" | "smallint" | "mediumint" | "int" | "integer" | "bigint" | "int2" | "int4" | "int8"
        | "smallserial" | "serial" | "bigserial" => "i64",
        "real" if matches!(driver, Driver::Postgres) => "f32",
        "float" if mysql => "f32",
        "float4" => "f32",
        "real" | "float" | "double" | "float8" => "f64",
        "decimal" | "numeric" => "Decimal",
        "char" | "varchar" | "character" | "nchar" | "nvarchar" | "text" | "tinytext" | "mediumtext"
        | "longtext" | "clob" | "enum" | "set" | "citext" => "String",
        "uuid" => "Uuid",
        "json" | "jsonb" => "serde_json::Value",
        "blob" | "tinyblob" | "mediumblob" | "longblob" | "bytea" | "binary" | "varbinary" => "Vec<u8>",
        "timestamp" | "timestamptz" | "datetime" => "Timestamp",
        "date" => "civil::Date",
        "time" | "timetz" => "civil::Time",
        "inet" => "IpAddr",
        _ => return None,
    })
}

/// The `use` path a field type needs, if any.
pub fn import_for(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "Decimal" => "laravel::numeric::Decimal",
        "Timestamp" => "laravel::time::Timestamp",
        t if t.starts_with("civil::") => "laravel::time::civil",
        "Uuid" => "laravel::str::Uuid",
        "Ulid" => "laravel::str::Ulid",
        "IpAddr" => "std::net::IpAddr",
        "PasswordHash" => "laravel::hash::PasswordHash",
        "RememberToken" => "laravel::auth::RememberToken",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mysql() {
        for (n, t) in [
            ("tinyint(1)", "bool"), ("bigint unsigned", "i64"), ("int(11)", "i64"), ("decimal(8,2)", "Decimal"),
            ("varchar(255)", "String"), ("enum('a','b')", "String"), ("json", "serde_json::Value"),
            ("datetime", "Timestamp"), ("timestamp", "Timestamp"), ("date", "civil::Date"), ("double", "f64"),
            ("float", "f32"), ("blob", "Vec<u8>"), ("uuid", "Uuid"),
        ] {
            assert_eq!(rust_type(Driver::MySql, n), Some(t), "{n}");
            assert_eq!(rust_type(Driver::MariaDb, n), Some(t), "{n}");
        }
    }

    #[test]
    fn postgres() {
        for (n, t) in [
            ("bigint", "i64"), ("integer", "i64"), ("character varying(255)", "String"),
            ("timestamp(0) without time zone", "Timestamp"), ("timestamp with time zone", "Timestamp"),
            ("uuid", "Uuid"), ("jsonb", "serde_json::Value"), ("numeric(10,2)", "Decimal"), ("boolean", "bool"),
            ("bytea", "Vec<u8>"), ("inet", "IpAddr"), ("double precision", "f64"), ("real", "f32"),
            ("time(0) without time zone", "civil::Time"),
        ] {
            assert_eq!(rust_type(Driver::Postgres, n), Some(t), "{n}");
        }
    }

    #[test]
    fn sqlite() {
        for (n, t) in [
            ("integer", "i64"), ("varchar", "String"), ("text", "String"), ("numeric", "Decimal"),
            ("datetime", "Timestamp"), ("real", "f64"), ("tinyint(1)", "bool"), ("blob", "Vec<u8>"),
        ] {
            assert_eq!(rust_type(Driver::Sqlite, n), Some(t), "{n}");
        }
    }

    #[test]
    fn unknown() {
        assert_eq!(rust_type(Driver::Postgres, "tsvector"), None);
    }

    #[test]
    fn imports() {
        assert_eq!(import_for("Decimal"), Some("laravel::numeric::Decimal"));
        assert_eq!(import_for("civil::Date"), Some("laravel::time::civil"));
        assert_eq!(import_for("PasswordHash"), Some("laravel::hash::PasswordHash"));
        assert_eq!(import_for("serde_json::Value"), None);
        assert_eq!(import_for("crate::enums::Plan"), None);
    }
}
