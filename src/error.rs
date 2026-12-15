use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("CSV requires one file per table")]
    CsvBundle,

    #[error("incorrect email or password")]
    InvalidCredentials,

    #[error("{endpoint} request failed (HTTP {status})")]
    Api { endpoint: &'static str, status: u16 },

    #[error("could not parse {endpoint} response")]
    Decode {
        endpoint: &'static str,
        #[source]
        source: serde_json::Error,
    },

    #[error("invalid date {0:?}: expected YYYY-MM-DD")]
    Date(String),

    #[error("\"from\" date ({from}) is after \"to\" date ({to})")]
    DateRange { from: String, to: String },

    #[error(transparent)]
    Http(#[from] reqwest::Error),

    #[error(transparent)]
    Csv(#[from] csv::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Toon(#[from] serde_toon2::Error),

    #[error(transparent)]
    Io(#[from] std::io::Error),
}
