//! Request failures, collected rather than swallowed.
//!
//! A full-history export makes thousands of requests, and one of them failing
//! used to mean a silently empty day and exit code 0. Every failure now lands
//! in a [`Warning`], which becomes a table in the output and a line on stderr.

use super::Progress;
use crate::error::{Error, Result};
use crate::table::{Cell, Table, TableBuilder};
use futures_util::stream::{self, StreamExt};
use std::collections::HashMap;
use std::future::Future;
use strum::IntoStaticStr;

#[derive(Clone, Copy, PartialEq, Eq, Debug, IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum WarningKind {
    /// The API answered, but not with success.
    Http,
    /// The API answered with something we could not parse.
    Decode,
    /// The request never completed.
    Transport,
    /// The response parsed, but the data in it was unusable or surprising.
    Data,
}

pub struct Warning {
    pub phase: &'static str,
    pub endpoint: &'static str,
    /// The date or id the request was for; empty for whole-account requests.
    pub key: String,
    pub kind: WarningKind,
    pub status: Option<u16>,
    pub message: String,
}

#[derive(Default)]
pub struct Warnings(Vec<Warning>);

impl Warnings {
    /// Runs a request, recording a failure and yielding the fallback rather than
    /// aborting the whole export for one endpoint.
    pub(super) async fn account<T: Default>(
        &mut self,
        key: &str,
        task: impl Future<Output = Result<T>>,
    ) -> T {
        task.await.unwrap_or_else(|error| {
            self.record("Account", key, &error);
            T::default()
        })
    }

    pub fn record(&mut self, phase: &'static str, key: &str, error: &Error) {
        let (kind, status, endpoint) = match error {
            Error::Api { endpoint, status } => (WarningKind::Http, Some(*status), *endpoint),
            Error::Decode { endpoint, .. } => (WarningKind::Decode, None, *endpoint),
            _ => (WarningKind::Transport, None, phase),
        };
        self.0.push(Warning {
            phase,
            endpoint,
            key: key.to_owned(),
            kind,
            status,
            message: error.to_string(),
        });
    }

    /// Records something wrong with the data rather than with the request.
    pub fn note(&mut self, phase: &'static str, key: &str, message: impl Into<String>) {
        self.0.push(Warning {
            phase,
            endpoint: phase,
            key: key.to_owned(),
            kind: WarningKind::Data,
            status: None,
            message: message.into(),
        });
    }

    /// Warnings about a request that did not succeed.
    ///
    /// Distinct from the total, because [`WarningKind::Data`] warnings are
    /// observations about the data rather than failures. Reconciliation flags
    /// roughly 1% of days on a multi-year account by design - YAZIO stores a
    /// day's totals as they were when logged, while this recomputes from the
    /// food database as it stands today - so counting those as failures makes
    /// `--strict` fire on every healthy export.
    pub fn failures(&self) -> usize {
        self.0
            .iter()
            .filter(|w| w.kind != WarningKind::Data)
            .count()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn into_table(self) -> Table {
        let mut builder = TableBuilder::new(
            "warnings",
            ["phase", "endpoint", "key", "kind", "status", "message"],
        );
        for warning in self.0 {
            builder.push(vec![
                Cell::Str(warning.phase.to_owned()),
                Cell::Str(warning.endpoint.to_owned()),
                Cell::opt_str(if warning.key.is_empty() {
                    None
                } else {
                    Some(warning.key)
                }),
                Cell::from(<&str>::from(warning.kind)),
                Cell::from(warning.status.map(|s| s as i64)),
                Cell::Str(warning.message),
            ]);
        }
        builder.finish()
    }
}

/// An index of what the export contains. Emitted always, because an empty table
/// encodes as `name[0]:` in TOON and JSON `[]` — both of which lose the column
/// list. This table is where that schema survives.
pub fn tables_table(tables: &[Table]) -> Table {
    let mut builder = TableBuilder::new("tables", ["name", "rows", "columns"]);
    for table in tables {
        builder.push(vec![
            Cell::Str(table.name.to_owned()),
            Cell::from(table.rows.len()),
            Cell::join(&table.columns, ";"),
        ]);
    }
    builder.finish()
}

pub(super) struct Batch<'a, P> {
    pub concurrency: usize,
    pub progress: &'a mut P,
    pub warnings: &'a mut Warnings,
}

impl<P: FnMut(Progress)> Batch<'_, P> {
    pub async fn fetch<'k, T, Fut: Future<Output = Result<T>>>(
        &mut self,
        keys: &'k [String],
        phase: &'static str,
        request: impl Fn(&'k str) -> Fut,
    ) -> HashMap<String, T> {
        let total = keys.len();
        (self.progress)(Progress {
            phase,
            done: 0,
            total,
        });
        let mut stream = stream::iter(keys)
            .map(|key| {
                let response = request(key);
                async move { (key, response.await) }
            })
            .buffer_unordered(self.concurrency.max(1))
            .enumerate();
        let mut out = HashMap::with_capacity(total);
        while let Some((index, (key, result))) = stream.next().await {
            (self.progress)(Progress {
                phase,
                done: index + 1,
                total,
            });
            match result {
                Ok(value) => {
                    out.insert(key.clone(), value);
                }
                Err(error) => self.warnings.record(phase, key, &error),
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "../tests/export/fetch.rs"]
mod tests;
