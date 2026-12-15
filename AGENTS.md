Keep the CLI and library installable from the same package.
Use synthetic accounts for wire tests. Never commit live responses, exports or credentials.
The byte fixtures omit only the tool version and generation time. Change them only for intentional format changes.
Run `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo test --locked --workspace`.
