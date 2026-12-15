use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// `GET /user`. Field set taken from a live v9 response, which differs from the
/// published v22 description: it carries `is_premium`, `pal`, `locale` and
/// `last_active_date`, and has no `activity_degree` or `food_database_country`.
#[derive(Deserialize)]
pub struct User {
    pub registration_date: String,
    pub uuid: Option<String>,
    pub email: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub sex: Option<String>,
    pub date_of_birth: Option<String>,
    pub body_height: Option<f64>,
    pub start_weight: Option<f64>,
    pub weight_change_per_week: Option<f64>,
    pub goal: Option<String>,
    pub pal: Option<f64>,
    pub city: Option<String>,
    pub country: Option<String>,
    pub language: Option<String>,
    pub locale: Option<String>,
    pub timezone_offset: Option<f64>,
    pub unit_mass: Option<String>,
    pub unit_energy: Option<String>,
    pub unit_length: Option<String>,
    pub unit_serving: Option<String>,
    pub unit_glucose: Option<String>,
    pub is_premium: Option<bool>,
    pub premium_type: Option<String>,
    pub login_type: Option<String>,
    pub email_confirmation_status: Option<String>,
    pub newsletter_opt_in: Option<bool>,
    pub last_active_date: Option<String>,
    pub reset_date: Option<String>,
    pub profile_image: Option<String>,
    pub user_token: Option<String>,
    pub stripe_customer_id: Option<String>,
    pub diet: Option<Diet>,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl User {
    #[cfg(test)]
    pub fn empty() -> Self {
        User {
            registration_date: String::new(),
            uuid: None,
            email: None,
            first_name: None,
            last_name: None,
            sex: None,
            date_of_birth: None,
            body_height: None,
            start_weight: None,
            weight_change_per_week: None,
            goal: None,
            pal: None,
            city: None,
            country: None,
            language: None,
            locale: None,
            timezone_offset: None,
            unit_mass: None,
            unit_energy: None,
            unit_length: None,
            unit_serving: None,
            unit_glucose: None,
            is_premium: None,
            premium_type: None,
            login_type: None,
            email_confirmation_status: None,
            newsletter_opt_in: None,
            last_active_date: None,
            reset_date: None,
            profile_image: None,
            user_token: None,
            stripe_customer_id: None,
            diet: None,
            tags: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
pub struct Diet {
    pub name: Option<String>,
    pub carb_percentage: Option<f64>,
    pub fat_percentage: Option<f64>,
    pub protein_percentage: Option<f64>,
}

/// `GET /user/settings`. All booleans plus one enum; modelled loosely so a new
/// toggle does not break the export.
#[derive(Deserialize, Default)]
pub struct Settings(pub BTreeMap<String, serde_json::Value>);

#[derive(Deserialize, Default)]
pub struct DietaryPreferences {
    pub restriction: Option<String>,
}

/// `GET /user/goals`. Keys are dotted (`energy.energy`, `activity.step`), so
/// this stays a map rather than a struct.
#[derive(Deserialize, Default)]
pub struct Goals(pub BTreeMap<String, f64>);

impl Goals {
    pub fn get(&self, key: &str) -> Option<f64> {
        self.0.get(key).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `GET /user/exercises/summary-daily`, one request for a whole range.
#[derive(Deserialize)]
pub struct ExerciseSummary {
    pub date: String,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub steps: f64,
    #[serde(default)]
    pub energy: f64,
}

/// `GET /user/bodyvalues/{type}?start&end`. The range form returns only these
/// two fields — the `/last` form's `id`/`gateway`/`source` are absent — and
/// `date` is a full timestamp.
#[derive(Deserialize)]
pub struct BodyValue {
    pub date: String,
    #[serde(default)]
    pub value: f64,
}

#[derive(Deserialize, Default)]
pub struct Feeling {
    pub note: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A day in `GET /user/streak`. The published description claims
/// `streak_count` and `freeze_count`; v9 sends neither.
#[derive(Deserialize)]
pub struct StreakDay {
    #[serde(default)]
    pub daytimes: Vec<String>,
    pub origin_of_recovery: Option<String>,
}

#[derive(Deserialize)]
pub struct Subscription {
    pub start: Option<String>,
    pub end: Option<String>,
    pub gateway: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub status: Option<String>,
    pub last_status_change_at: Option<String>,
    pub base_plan_id: Option<String>,
}

#[derive(Deserialize)]
pub struct FastingSession {
    pub key: Option<String>,
    pub start: Option<String>,
    pub end: Option<String>,
    #[serde(default)]
    pub fasting_periods: Vec<FastingPeriod>,
    #[serde(default)]
    pub patches: Vec<FastingPatch>,
}

#[derive(Deserialize)]
pub struct FastingPeriod {
    pub start: FastingBoundary,
    pub end: FastingBoundary,
}

#[derive(Deserialize)]
pub struct FastingBoundary {
    #[serde(default)]
    pub day: i64,
    pub time: Option<String>,
}

#[derive(Deserialize)]
pub struct FastingPatch {
    #[serde(default)]
    pub period_index: i64,
    pub start: Option<String>,
    pub end: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct DailyNutrients {
    pub date: String,
    #[serde(default)]
    pub energy: f64,
    #[serde(default)]
    pub carb: f64,
    #[serde(default)]
    pub protein: f64,
    #[serde(default)]
    pub fat: f64,
    #[serde(default)]
    pub energy_goal: f64,
}

#[derive(Deserialize, Default)]
pub struct ConsumedItems {
    #[serde(default)]
    pub products: Vec<ConsumedProduct>,
    #[serde(default)]
    pub recipe_portions: Vec<RecipePortion>,
    #[serde(default)]
    pub simple_products: Vec<SimpleProduct>,
    /// Any other collection the day carries.
    ///
    /// A fourth kind of diary entry would otherwise vanish without trace, and
    /// would surface only as reconciliation noise indistinguishable from the
    /// edited-product case that is expected and unfixable. `SimpleProduct`
    /// already keeps its unknowns for exactly this reason; this is the same
    /// idea one level up.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ConsumedItems {
    /// Names of unmodelled collections that actually contain something.
    ///
    /// An empty array is not worth reporting: YAZIO sends several, and a key
    /// that is always empty tells nobody anything.
    pub fn unknown_collections(&self) -> impl Iterator<Item = &str> {
        self.extra.iter().filter_map(|(key, value)| {
            matches!(value, serde_json::Value::Array(items) if !items.is_empty())
                .then_some(key.as_str())
        })
    }
}

#[derive(Deserialize)]
pub struct ConsumedProduct {
    pub id: Option<String>,
    pub product_id: String,
    pub date: String,
    pub daytime: String,
    pub amount: f64,
    pub serving: Option<String>,
    pub serving_quantity: Option<f64>,
}

#[derive(Deserialize)]
pub struct RecipePortion {
    pub id: Option<String>,
    pub recipe_id: String,
    pub date: String,
    pub daytime: String,
    #[serde(default)]
    pub portion_count: f64,
}

#[derive(Deserialize)]
pub struct SimpleProduct {
    pub id: Option<String>,
    pub date: String,
    pub daytime: String,
    pub name: Option<String>,
    /// Undocumented anywhere, but real: quick-add entries record whether the
    /// app estimated their nutrients rather than the user entering them.
    #[serde(default)]
    pub is_ai_generated: Option<bool>,
    #[serde(default)]
    pub nutrients: Nutrients,
    /// Quick-added entries were never captured in any published description of
    /// the API, so anything we did not model is kept here and reported rather
    /// than silently dropped.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
pub struct Recipe {
    pub name: Option<String>,
    pub locale: Option<String>,
    #[serde(default)]
    pub portion_count: f64,
    #[serde(default)]
    pub is_yazio_recipe: bool,
    #[serde(default)]
    pub is_pro_recipe: bool,
    /// Per *one portion*, not for the whole recipe. Established against a real
    /// recipe: 69.09 kcal here with `portion_count` 16 accounted for exactly
    /// the 207.27 kcal that a 3-portion diary entry contributed to YAZIO's own
    /// daily total.
    #[serde(default)]
    pub nutrients: Nutrients,
    #[serde(default)]
    pub servings: Vec<RecipeServing>,
    #[serde(default)]
    pub instructions: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
pub struct RecipeServing {
    pub product_id: Option<String>,
    pub name: Option<String>,
    pub producer: Option<String>,
    #[serde(default)]
    pub amount: f64,
    pub base_unit: Option<String>,
    pub serving: Option<String>,
    pub serving_quantity: Option<f64>,
    pub note: Option<String>,
}

#[derive(Deserialize)]
pub struct Product {
    pub name: Option<String>,
    pub producer: Option<String>,
    pub category: Option<String>,
    pub base_unit: Option<String>,
    #[serde(default)]
    pub is_verified: bool,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(default)]
    pub has_ean: bool,
    /// v9 answers `null` for these three where the published v22 description
    /// promises arrays, so they default rather than fail to parse.
    #[serde(default)]
    pub eans: Vec<String>,
    #[serde(default)]
    pub countries: Vec<String>,
    pub language: Option<String>,
    pub updated_at: Option<String>,
    #[serde(default)]
    pub servings: Vec<ProductServing>,
    // per base unit (gram or millilitre); multiply by `amount` for the total
    #[serde(default)]
    pub nutrients: Nutrients,
}

#[derive(Deserialize)]
pub struct ProductServing {
    pub serving: Option<String>,
    #[serde(default)]
    pub amount: f64,
}

#[derive(Deserialize, Default)]
pub struct Exercises {
    pub activity: Option<Activity>,
    /// Logged workouts. This account has none on any day sampled, so the field
    /// set follows the published description; unknown keys are captured.
    #[serde(default)]
    pub training: Vec<Training>,
    #[serde(default)]
    pub custom_training: Vec<Training>,
}

#[derive(Deserialize, Clone)]
pub struct Activity {
    #[serde(default)]
    pub energy: f64,
    #[serde(default)]
    pub steps: f64,
    #[serde(default)]
    pub distance: f64,
    #[serde(default)]
    pub duration: f64,
    pub source: Option<String>,
    pub gateway: Option<String>,
}

#[derive(Deserialize)]
pub struct Training {
    pub id: Option<String>,
    pub name: Option<String>,
    pub note: Option<String>,
    #[serde(default)]
    pub energy: f64,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub distance: f64,
    #[serde(default)]
    pub steps: f64,
    pub gateway: Option<String>,
    pub source: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct Water {
    #[serde(default)]
    pub water_intake: f64,
}

#[derive(Deserialize, Default, Clone)]
pub struct Nutrients(HashMap<String, f64>);

impl Nutrients {
    /// Every key the API sent. Keys absent here were omitted by YAZIO, which is
    /// distinct from a key it reported as zero.
    pub fn iter(&self) -> impl Iterator<Item = (&str, f64)> + '_ {
        self.0.iter().map(|(k, v)| (k.as_str(), *v))
    }

    #[cfg(test)]
    pub fn from_pairs(pairs: &[(&str, f64)]) -> Self {
        Nutrients(pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect())
    }
}
