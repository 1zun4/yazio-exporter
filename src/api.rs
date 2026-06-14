use crate::error::{Error, Result};
use crate::model::*;
use reqwest::StatusCode;
use serde::de::DeserializeOwned;

pub const DEFAULT_BASE: &str = "https://yzapi.yazio.com";

// the official app's OAuth credentials (not user secrets), required by the password grant
const CLIENT_ID: &str = "1_4hiybetvfksgw40o0sog4s884kwc840wwso8go4k8c04goo4c";
const CLIENT_SECRET: &str = "6rok2m65xuskgkgogw40wkkk8sw0osg84s8cggsc4woos4s8o";

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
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
            token: None,
        }
    }

    pub async fn login(&mut self, email: &str, password: &str) -> Result<()> {
        let body = serde_json::json!({
            "client_id": CLIENT_ID,
            "client_secret": CLIENT_SECRET,
            "username": email,
            "password": password,
            "grant_type": "password",
        });
        let resp = self
            .http
            .post(format!("{}/v9/oauth/token", self.base))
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
        let token: Token = decode("login", &resp.text().await?)?;
        self.token = Some(token.access_token);
        Ok(())
    }

    async fn get<T: DeserializeOwned>(&self, endpoint: &'static str, path: String) -> Result<T> {
        let resp = self
            .http
            .get(format!("{}{path}", self.base))
            .bearer_auth(self.token.as_deref().unwrap_or_default())
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(Error::Api {
                endpoint,
                status: resp.status().as_u16(),
            });
        }
        decode(endpoint, &resp.text().await?)
    }

    pub async fn user(&self) -> Result<User> {
        self.get("user", "/v9/user".into()).await
    }

    pub async fn daily_nutrients(&self, from: &str, to: &str) -> Result<Vec<DailyNutrients>> {
        let path = format!("/v9/user/consumed-items/nutrients-daily?start={from}&end={to}");
        self.get("daily nutrients", path).await
    }

    pub async fn consumed(&self, date: &str) -> Result<ConsumedItems> {
        self.get(
            "consumed items",
            format!("/v9/user/consumed-items?date={date}"),
        )
        .await
    }

    pub async fn product(&self, id: &str) -> Result<Product> {
        self.get("product", format!("/v9/products/{id}")).await
    }

    pub async fn exercises(&self, date: &str) -> Result<Exercises> {
        self.get("exercises", format!("/v9/user/exercises?date={date}"))
            .await
    }

    pub async fn water(&self, date: &str) -> Result<Water> {
        self.get("water intake", format!("/v9/user/water-intake?date={date}"))
            .await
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
