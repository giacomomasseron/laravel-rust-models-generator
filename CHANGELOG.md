# Changelog

All notable changes to `laravel-models-generator` (Laravel Rust) will be documented in this file.

## Unreleased

- Requires Laravel Rust 0.7.
- A column or relationship named `load_where` gets a trailing underscore, because models now have a method with that name.

## 0.0.1 - 2026-12-03

First release: a Rust port of [giacomomasseron/laravel-models-generator](https://github.com/giacomomasseron/laravel-models-generator) for [Laravel Rust](https://laravel.com/rust).

- `laravel laravel-models-generator:generate` with `-c`, `-s`, `-t` and `-f`.
- PostgreSQL, MySQL, MariaDB and SQLite, read through the framework's schema inspector.
- `belongs_to`, `has_many`, `belongs_to_many`, `morph_to` and `morph_many` relationships.
- Factories in the model file.
- Foreign-key fields take the type of the key they reference, read from hand-written models too (the starter `User` has a `u64` key).
- Generated files are marked. Files without the marker are never touched, and a run whose output doesn't compile is rolled back.
- Fixed compared with the PHP package: relationship names strip only the `_id` suffix (`video_id` gives `video`, not `veo`), standard pivots name the relation after the related table (`post_tag` gives `tags`), and `belongs_to_many` uses the pivot's foreign-key columns.
