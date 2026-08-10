use crate::error::{Error, Result};
use crate::model::*;
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

pub const DEFAULT_BASE: &str = "https://yzapi.yazio.com";

/// The API version every path is prefixed with.
///
/// v9 is long superseded — the current app speaks v22 — but it answers every
/// endpoint this tool needs and, unlike v22, does not check the client version
/// in the `User-Agent`. v22 replies `403 version_blocked` to everything except
/// the token exchange once YAZIO retires the build a client claims to be, which
/// would brick this tool on their release schedule rather than ours. Overridable
/// all the same, via `--api-version`.
pub const API_VERSION: &str = "v9";

/// The user-agent the current iOS app sends, needed only if you switch to a
/// version that enforces the check.
pub const IOS_USER_AGENT: &str =
    "YAZIO/26.30.1 (com.yazio.ios.YAZIO; build:2607271240; iOS 27.0.0) Ktor";

/// The app's own OAuth credentials, not user secrets: every install ships the
/// same pair, and the password grant will not run without them.
const CLIENT_ID: &str = "1_4hiybetvfksgw40o0sog4s884kwc840wwso8go4k8c04goo4c";
const CLIENT_SECRET: &str = "6rok2m65xuskgkgogw40wkkk8sw0osg84s8cggsc4woos4s8o";
/// The pair the v22-era iOS app ships; the v9 pair is rejected there.
const CLIENT_ID_V22: &str = "3_5rbw4kehpugw8ogsc8ck8oo4ogswgckcskc04gcg8kk8k48ssw";
const CLIENT_SECRET_V22: &str = "25gdtt1hvdi8gwowoww4oo88sgsw0oo04o0og0kkgwwks8k0k";

#[derive(Default)]
struct Tokens {
    access: Option<String>,
    refresh: Option<String>,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    version: String,
    tokens: Arc<RwLock<Tokens>>,
}

impl Client {
    pub fn new() -> Self {
        Self::with_base(DEFAULT_BASE)
    }

    pub fn with_base(base: impl Into<String>) -> Self {
        let base = base.into().trim_end_matches('/').to_owned();
        Self {
            http: reqwest::Client::new(),
            base,
            version: API_VERSION.to_owned(),
            tokens: Arc::new(RwLock::new(Tokens::default())),
        }
    }

    pub fn api_version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into().trim_matches('/').to_owned();
        self
    }

    /// Sets the `User-Agent` sent on every request. Only newer API versions
    /// care, and they reject anything they do not recognise.
    pub fn user_agent(mut self, user_agent: &str) -> Result<Self> {
        self.http = reqwest::Client::builder().user_agent(user_agent).build()?;
        Ok(self)
    }

    fn version(&self) -> &str {
        &self.version
    }

    fn oauth_credentials(&self) -> (&'static str, &'static str) {
        if self.version == "v9" {
            (CLIENT_ID, CLIENT_SECRET)
        } else {
            (CLIENT_ID_V22, CLIENT_SECRET_V22)
        }
    }

    pub async fn login(&self, email: &str, password: &str) -> Result<()> {
        let (client_id, client_secret) = self.oauth_credentials();
        let token = self
            .token_request(serde_json::json!({
                "client_id": client_id,
                "client_secret": client_secret,
                "username": email,
                "password": password,
                "grant_type": "password",
            }))
            .await?;
        self.store(token).await;
        Ok(())
    }

    async fn token_request(&self, body: serde_json::Value) -> Result<Token> {
        let version = self.version();
        let resp = self
            .http
            .post(format!("{}/{version}/oauth/token", self.base))
            .json(&body)
            .send()
            .await?;

        match resp.status() {
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => {
                return Err(Error::InvalidCredentials);
            }
            s if !s.is_success() => {
                return Err(Error::Api {
                    endpoint: "login",
                    status: s.as_u16(),
                });
            }
            _ => {}
        }
        decode("login", &resp.text().await?)
    }

    async fn store(&self, token: Token) {
        let mut tokens = self.tokens.write().await;
        tokens.access = Some(token.access_token);
        // YAZIO does not always return a new refresh token; keep the old one
        tokens.refresh = token.refresh_token.or(tokens.refresh.take());
    }

    /// Exchanges the refresh token for a new access token.
    ///
    /// A full-history export makes thousands of requests over many minutes, so
    /// outliving the access token is routine rather than exotic. Returns
    /// `false` when there is nothing to refresh with.
    async fn refresh(&self, stale: Option<String>) -> Result<bool> {
        let tokens = self.tokens.write().await;
        // another task may have refreshed while this one waited for the lock
        if tokens.access.is_some() && tokens.access != stale {
            return Ok(true);
        }
        let Some(refresh) = tokens.refresh.clone() else {
            return Ok(false);
        };
        drop(tokens);

        let (client_id, client_secret) = self.oauth_credentials();
        let token = self
            .token_request(serde_json::json!({
                "client_id": client_id,
                "client_secret": client_secret,
                "refresh_token": refresh,
                "grant_type": "refresh_token",
            }))
            .await?;
        self.store(token).await;
        Ok(true)
    }

    async fn access_token(&self) -> Option<String> {
        self.tokens.read().await.access.clone()
    }

    async fn get<T: DeserializeOwned>(&self, endpoint: &'static str, path: String) -> Result<T> {
        let mut refreshed = false;
        loop {
            let token = self.access_token().await;
            let resp = self
                .http
                .get(format!("{}{path}", self.base))
                .bearer_auth(token.as_deref().unwrap_or_default())
                .send()
                .await?;

            if resp.status() == StatusCode::UNAUTHORIZED && !refreshed {
                refreshed = true;
                if self.refresh(token).await? {
                    continue;
                }
            }
            if !resp.status().is_success() {
                return Err(Error::Api {
                    endpoint,
                    status: resp.status().as_u16(),
                });
            }
            return decode(endpoint, &resp.text().await?);
        }
    }

    /// Like [`Client::get`], but treats `404` as "nothing recorded" rather than
    /// as a failure. A day with no water logged is not an error, and must not
    /// end up in the warnings table.
    async fn get_opt<T: DeserializeOwned>(
        &self,
        endpoint: &'static str,
        path: String,
    ) -> Result<Option<T>> {
        match self.get(endpoint, path).await {
            Ok(value) => Ok(Some(value)),
            Err(Error::Api { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn user(&self) -> Result<User> {
        self.get("user", format!("/{}/user", self.version())).await
    }

    pub async fn daily_nutrients(&self, from: &str, to: &str) -> Result<Vec<DailyNutrients>> {
        let path = format!(
            "/{}/user/consumed-items/nutrients-daily?start={from}&end={to}",
            self.version()
        );
        self.get("daily nutrients", path).await
    }

    pub async fn consumed(&self, date: &str) -> Result<ConsumedItems> {
        self.get(
            "consumed items",
            format!("/{}/user/consumed-items?date={date}", self.version()),
        )
        .await
    }

    pub async fn product(&self, id: &str) -> Result<Product> {
        self.get("product", format!("/{}/products/{id}", self.version()))
            .await
    }

    /// Public recipes and the user's own share a schema but live at different
    /// paths, and a diary entry does not say which kind it references.
    pub async fn recipe(&self, id: &str) -> Result<Recipe> {
        match self
            .get_opt("recipe", format!("/{}/recipes/{id}", self.version()))
            .await?
        {
            Some(recipe) => Ok(recipe),
            None => {
                self.get(
                    "user recipe",
                    format!("/{}/user/recipes/{id}", self.version()),
                )
                .await
            }
        }
    }

    pub async fn exercises(&self, date: &str) -> Result<Exercises> {
        self.get(
            "exercises",
            format!("/{}/user/exercises?date={date}", self.version()),
        )
        .await
    }

    pub async fn settings(&self) -> Result<Settings> {
        self.get("settings", format!("/{}/user/settings", self.version()))
            .await
    }

    pub async fn dietary_preferences(&self) -> Result<DietaryPreferences> {
        self.get(
            "dietary preferences",
            format!("/{}/user/dietary-preferences", self.version()),
        )
        .await
    }

    pub async fn subscriptions(&self) -> Result<Vec<Subscription>> {
        self.get(
            "subscription",
            format!("/{}/user/subscription", self.version()),
        )
        .await
    }

    pub async fn streak(&self) -> Result<HashMap<String, StreakDay>> {
        self.get("streak", format!("/{}/user/streak", self.version()))
            .await
    }

    pub async fn fasting_history(&self) -> Result<Vec<FastingSession>> {
        self.get(
            "fasting history",
            format!("/{}/user/fasting-countdowns/history", self.version()),
        )
        .await
    }

    /// One request for the whole range, unlike `exercises`.
    pub async fn exercise_summary(&self, from: &str, to: &str) -> Result<Vec<ExerciseSummary>> {
        self.get(
            "exercise summary",
            format!(
                "/{}/user/exercises/summary-daily?start={from}&end={to}",
                self.version()
            ),
        )
        .await
    }

    /// Body values by kind (`weight`, `body_fat`, `waist`, …) over a range.
    ///
    /// The range form is undocumented — the published description only has
    /// `weight/last?date=` — but it answers for every kind tried, and it is the
    /// only affordable way to export a multi-year history. The `/last` form,
    /// by contrast, 400s for anything but `weight`.
    pub async fn body_values(&self, kind: &str, from: &str, to: &str) -> Result<Vec<BodyValue>> {
        self.get(
            "body values",
            format!(
                "/{}/user/bodyvalues/{kind}?start={from}&end={to}",
                self.version()
            ),
        )
        .await
    }

    pub async fn goals(&self, date: &str) -> Result<Goals> {
        Ok(self
            .get_opt(
                "goals",
                format!("/{}/user/goals?date={date}", self.version()),
            )
            .await?
            .unwrap_or_default())
    }

    pub async fn goals_unmodified(&self, date: &str) -> Result<Goals> {
        Ok(self
            .get_opt(
                "unmodified goals",
                format!("/{}/user/goals/unmodified?date={date}", self.version()),
            )
            .await?
            .unwrap_or_default())
    }

    pub async fn feeling(&self, date: &str) -> Result<Feeling> {
        Ok(self
            .get_opt(
                "feeling",
                format!("/{}/user/feeling?date={date}", self.version()),
            )
            .await?
            .unwrap_or_default())
    }

    pub async fn water(&self, date: &str) -> Result<Water> {
        // no record for the day means none was drunk, not a failure
        Ok(self
            .get_opt(
                "water intake",
                format!("/{}/user/water-intake?date={date}", self.version()),
            )
            .await?
            .unwrap_or_default())
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

fn decode<T: DeserializeOwned>(endpoint: &'static str, body: &str) -> Result<T> {
    serde_json::from_str(body).map_err(|source| Error::Decode { endpoint, source })
}
