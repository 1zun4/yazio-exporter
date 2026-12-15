pub mod api;
pub mod error;
pub mod export;
pub mod table;

pub use api::{Client, DEFAULT_BASE, model};
pub use dataset::Dataset;
pub use error::{Error, Result};
pub use export::{ExportOptions, Progress, Report, Stats, export};
pub use export::{dataset, fetch, nutrient, tables};
pub use fetch::{Warning, WarningKind};
pub use format::{Format, Layout};
pub use table::format;
pub use table::{Cell, Table, TableBuilder};
