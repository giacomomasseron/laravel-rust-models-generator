//! Generate Laravel Rust models from an existing database.

pub mod command;
pub mod config;
pub mod factory;
pub mod generate;
pub mod model;
pub mod naming;
pub mod relations;
pub mod render;
pub mod schema;
pub mod types;
pub mod write;

pub use config::Config;

use laravel::config::{Config as AppConfig, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

/// Registers the `laravel-models-generator:generate` command and the [`Config`] section.
pub struct ModelsGeneratorServiceProvider;

impl ServiceProvider for ModelsGeneratorServiceProvider {
    fn config(&self, config: &mut AppConfig, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
